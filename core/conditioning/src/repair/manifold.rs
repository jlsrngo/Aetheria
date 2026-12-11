//! Non-manifold repair (duplicate strip, fin prune, pinch-vertex split).
use crate::mesh::Mesh;
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet, VecDeque};

use super::weld::compact_unused_verts;

/// Resolve non-manifold geometry common in raw photogrammetry & GenAI scans:
/// 1) Strip duplicate/overlapping faces (same 3 vertex indices).
/// 2) Prune non-manifold fin triangles on edges shared by >2 faces (preferring removal of
///    dangling boundary fins or lowest-area outlier faces until all edges have <=2 faces).
/// 3) Split non-manifold "pinch" vertices whose incident triangles form >1 edge-connected fan.
/// Returns total actions performed (faces removed + vertices split).
pub fn repair_non_manifold(mesh: &mut Mesh) -> usize {
    let mut actions = 0usize;
    let keep_uvs = mesh.has_uvs();
    let keep_colors = mesh.has_colors();
    let keep_mats = mesh.has_materials();
    let keep_parts = mesh.has_parts();

    // 1. Deduplicate identical vertex-set faces & degenerate triangles
    let mut seen: HashSet<[usize; 3]> = HashSet::with_capacity(mesh.tris.len());
    let mut alive = vec![true; mesh.tris.len()];
    for (ti, &t) in mesh.tris.iter().enumerate() {
        if t[0] == t[1] || t[1] == t[2] || t[2] == t[0] || mesh.tri_area(t) < 1e-14 {
            alive[ti] = false;
            actions += 1;
            continue;
        }
        let mut canon = t;
        canon.sort_unstable();
        if !seen.insert(canon) {
            alive[ti] = false;
            actions += 1;
        }
    }

    // 2. Iteratively resolve non-manifold edges (edges with >2 incident alive triangles)
    for _pass in 0..8 {
        let mut edge_tris: HashMap<(usize, usize), Vec<usize>> =
            HashMap::with_capacity(mesh.tris.len() * 2);
        for (ti, &t) in mesh.tris.iter().enumerate() {
            if !alive[ti] {
                continue;
            }
            for (u, v) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                let k = if u < v { (u, v) } else { (v, u) };
                edge_tris.entry(k).or_default().push(ti);
            }
        }
        let mut nm_edges: Vec<((usize, usize), Vec<usize>)> = edge_tris
            .iter()
            .filter(|(_, ts)| ts.len() > 2)
            .map(|(&k, ts)| (k, ts.clone()))
            .collect();
        if nm_edges.is_empty() {
            break;
        }
        // Sort deterministically by edge key
        nm_edges.sort_by_key(|(k, _)| *k);

        let mut removed_any = false;
        for (_, ts) in nm_edges {
            let live_ts: Vec<usize> = ts.into_iter().filter(|&ti| alive[ti]).collect();
            if live_ts.len() <= 2 {
                continue;
            }
            // Score each face on this non-manifold edge: faces with boundary edges (fins) or tiny area
            // are dropped first; faces sharing 2 manifold edges with neighbors are kept.
            let mut scored: Vec<(usize, usize, f64)> = live_ts
                .iter()
                .map(|&ti| {
                    let t = mesh.tris[ti];
                    let mut manifold_edges = 0usize;
                    for (u, v) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                        let k = if u < v { (u, v) } else { (v, u) };
                        if edge_tris.get(&k).map_or(0, |v| v.len()) == 2 {
                            manifold_edges += 1;
                        }
                    }
                    (ti, manifold_edges, mesh.tri_area(t))
                })
                .collect();
            // Keep the top 2 faces (highest manifold_edges, then largest area)
            scored.sort_by(|a, b| {
                b.1.cmp(&a.1)
                    .then_with(|| b.2.partial_cmp(&a.2).unwrap_or(Ordering::Equal))
            });
            for &(drop_ti, _, _) in &scored[2..] {
                if alive[drop_ti] {
                    alive[drop_ti] = false;
                    actions += 1;
                    removed_any = true;
                }
            }
        }
        if !removed_any {
            break;
        }
    }

    // Apply face removals
    if actions > 0 {
        let mut new_tris = Vec::with_capacity(mesh.tris.len());
        let mut new_uvs = Vec::new();
        let mut new_mats = Vec::new();
        let mut new_parts = Vec::new();
        for (ti, &t) in mesh.tris.iter().enumerate() {
            if alive[ti] {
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
    }

    // 3. Split true non-manifold "pinch" vertices (e.g., two closed shells touching at one vertex).
    // Do NOT split open boundary bowtie vertices caused by temporary holes prior to `fill_holes`,
    // otherwise hole-filling creates coincident duplicate vertices that re-merge on downstream weld!
    let nv = mesh.verts.len();
    let mut v_tris: Vec<Vec<usize>> = vec![Vec::new(); nv];
    for (ti, &t) in mesh.tris.iter().enumerate() {
        v_tris[t[0]].push(ti);
        v_tris[t[1]].push(ti);
        v_tris[t[2]].push(ti);
    }

    for vi in 0..nv {
        let inc = &v_tris[vi];
        if inc.len() <= 2 {
            continue;
        }
        // Build local edge-adjacency between triangles incident to `vi` (sharing an edge touching `vi`)
        let mut local_edges: HashMap<usize, Vec<usize>> = HashMap::new();
        for (li, &ti) in inc.iter().enumerate() {
            let t = mesh.tris[ti];
            for &x in &t {
                if x != vi {
                    local_edges.entry(x).or_default().push(li);
                }
            }
        }
        let mut local_adj: Vec<Vec<usize>> = vec![Vec::new(); inc.len()];
        for list in local_edges.values() {
            if list.len() == 2 {
                local_adj[list[0]].push(list[1]);
                local_adj[list[1]].push(list[0]);
            }
        }
        let mut vis = vec![false; inc.len()];
        let mut fans: Vec<(Vec<usize>, bool)> = Vec::new();
        for start in 0..inc.len() {
            if vis[start] {
                continue;
            }
            let mut fan = Vec::new();
            let mut is_closed_umbrella = true;
            let mut q = VecDeque::new();
            vis[start] = true;
            q.push_back(start);
            while let Some(u) = q.pop_front() {
                if local_adj[u].len() != 2 {
                    is_closed_umbrella = false;
                }
                fan.push(inc[u]);
                for &w in &local_adj[u] {
                    if !vis[w] {
                        vis[w] = true;
                        q.push_back(w);
                    }
                }
            }
            fans.push((fan, is_closed_umbrella));
        }
        if fans.len() > 1 && fans.iter().any(|(_, closed)| *closed) {
            for (fan, _) in fans.into_iter().skip(1) {
                let new_vi = mesh.verts.len();
                mesh.verts.push(mesh.verts[vi]);
                if keep_colors {
                    mesh.colors.push(mesh.colors[vi]);
                }
                for ti in fan {
                    for x in &mut mesh.tris[ti] {
                        if *x == vi {
                            *x = new_vi;
                        }
                    }
                }
                actions += 1;
            }
        }
    }

    if actions > 0 {
        compact_unused_verts(mesh);
    }
    actions
}
