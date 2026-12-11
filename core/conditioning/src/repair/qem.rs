//! Garland-Heckbert quadric-error decimation.
use crate::math::{SymMat4, Vec3};
use crate::mesh::Mesh;
use crate::qem_policy::{extract_live_qem_features, score_qem_multiplier};
use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap, HashSet};

use super::weld::compact_unused_verts;

#[derive(Clone, Copy)]
struct CollapseCandidate {
    cost: f64,
    u: usize,
    v: usize,
    ver_u: u32,
    ver_v: u32,
    pos: Vec3,
}

impl PartialEq for CollapseCandidate {
    fn eq(&self, other: &Self) -> bool {
        self.cost == other.cost
    }
}
impl Eq for CollapseCandidate {}
impl Ord for CollapseCandidate {
    fn cmp(&self, other: &Self) -> Ordering {
        other
            .cost
            .partial_cmp(&self.cost)
            .unwrap_or(Ordering::Equal)
    }
}
impl PartialOrd for CollapseCandidate {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Garland-Heckbert Quadric Error Metric (QEM) edge-collapse decimation.
/// Reduces `mesh` toward `target_tris` while preserving silhouette, boundary edges,
/// manifoldness, and preventing triangle fold-overs.
pub fn decimate_qem(mesh: &mut Mesh, target_tris: usize) {
    let target_tris = target_tris.max(4);
    if mesh.tris.len() <= target_tris {
        return;
    }

    let nv = mesh.verts.len();
    let nt = mesh.tris.len();

    let mut verts = mesh.verts.clone();
    let keep_colors = mesh.has_colors();
    let mut colors = if keep_colors {
        mesh.colors.clone()
    } else {
        Vec::new()
    };
    let keep_mats = mesh.has_materials();
    let tri_mat = if keep_mats {
        mesh.tri_mat.clone()
    } else {
        Vec::new()
    };
    let keep_parts = mesh.has_parts();
    let tri_part = if keep_parts {
        mesh.tri_part.clone()
    } else {
        Vec::new()
    };
    let mut tris = mesh.tris.clone();
    let mut tri_alive = vec![true; nt];
    let mut vert_alive = vec![true; nv];
    let mut vert_ver = vec![0u32; nv];
    let mut vert_tris: Vec<Vec<usize>> = vec![Vec::new(); nv];
    let mut quadrics = vec![SymMat4::zero(); nv];

    // Count undirected edges to detect boundary edges
    let mut edge_cnt: HashMap<(usize, usize), usize> = HashMap::with_capacity(nt * 2);
    for (ti, &t) in tris.iter().enumerate() {
        let a = verts[t[0]];
        let b = verts[t[1]];
        let c = verts[t[2]];
        let n = (b - a).cross(c - a).norm();
        if n.len_sq() > 1e-12 {
            let d = -n.dot(a);
            let q = SymMat4::from_plane(n.x, n.y, n.z, d);
            for &vi in &t {
                quadrics[vi] = quadrics[vi].add(&q);
            }
        }
        for &vi in &t {
            vert_tris[vi].push(ti);
        }
        for (u, v) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
            let k = if u < v { (u, v) } else { (v, u) };
            *edge_cnt.entry(k).or_insert(0) += 1;
        }
    }

    // Detect material-seam & part-seam vertices so multi-material / multi-part borders stay sharp
    let mut is_mat_seam = vec![false; nv];
    if keep_mats || keep_parts {
        for vi in 0..nv {
            if let Some(&first_ti) = vert_tris[vi].first() {
                let mat_seam = keep_mats
                    && vert_tris[vi]
                        .iter()
                        .any(|&ti| tri_mat[ti] != tri_mat[first_ti]);
                let part_seam = keep_parts
                    && vert_tris[vi]
                        .iter()
                        .any(|&ti| tri_part[ti] != tri_part[first_ti]);
                if mat_seam || part_seam {
                    is_mat_seam[vi] = true;
                }
            }
        }
    }

    // Add strong perpendicular preservation planes along boundary edges
    let mut is_boundary_vert = vec![false; nv];
    for (&(u, v), &cnt) in &edge_cnt {
        if cnt == 1 {
            is_boundary_vert[u] = true;
            is_boundary_vert[v] = true;
            let e = (verts[v] - verts[u]).norm();
            // Pick arbitrary perpendicular plane weighted 25x
            let up = if e.z.abs() < 0.9 {
                Vec3::new(0.0, 0.0, 1.0)
            } else {
                Vec3::new(1.0, 0.0, 0.0)
            };
            let n = e.cross(up).norm();
            let d = -n.dot(verts[u]);
            let q = SymMat4::from_plane(n.x, n.y, n.z, d).scale(25.0);
            quadrics[u] = quadrics[u].add(&q);
            quadrics[v] = quadrics[v].add(&q);
        }
    }

    let diag = mesh.aabb().size().len().max(1e-5);
    let diag2 = diag * diag;

    let make_candidate = |u: usize,
                          v: usize,
                          verts: &[Vec3],
                          tris: &[[usize; 3]],
                          tri_alive: &[bool],
                          vert_tris: &[Vec<usize>],
                          quadrics: &[SymMat4],
                          vert_ver: &[u32],
                          is_b: &[bool],
                          is_ms: &[bool]|
     -> CollapseCandidate {
        let q = quadrics[u].add(&quadrics[v]);
        let mid = (verts[u] + verts[v]) * 0.5;
        let (pos, raw_cost) = if let Some(opt) = q.solve_optimal() {
            // Clamp wild optimal points that jump far outside edge segment
            let edge_len = (verts[v] - verts[u]).len().max(1e-6);
            if (opt - mid).len() <= edge_len * 1.5 {
                (opt, q.eval(opt).max(0.0))
            } else {
                let c0 = q.eval(verts[u]).max(0.0);
                let c1 = q.eval(verts[v]).max(0.0);
                let cm = q.eval(mid).max(0.0);
                if cm <= c0 && cm <= c1 {
                    (mid, cm)
                } else if c0 <= c1 {
                    (verts[u], c0)
                } else {
                    (verts[v], c1)
                }
            }
        } else {
            let c0 = q.eval(verts[u]).max(0.0);
            let c1 = q.eval(verts[v]).max(0.0);
            let cm = q.eval(mid).max(0.0);
            if cm <= c0 && cm <= c1 {
                (mid, cm)
            } else if c0 <= c1 {
                (verts[u], c0)
            } else {
                (verts[v], c1)
            }
        };
        let mult = match extract_live_qem_features(
            verts,
            tris,
            tri_alive,
            vert_tris,
            u,
            v,
            pos,
            raw_cost,
            diag,
            is_b[u] || is_b[v],
        ) {
            Some(feat) => score_qem_multiplier(&feat),
            None => 1e4, // Currently folds/degenerates 1-ring; defer behind valid collapses
        };
        let mut cost = (raw_cost / diag2 + 1e-10) * mult;
        if is_b[u] != is_b[v] {
            cost += 1e3; // strongly discourage collapsing interior onto boundary
        }
        if is_ms[u] != is_ms[v] {
            cost += 0.25; // discourage drifting material seams across multi-material parts
        }
        CollapseCandidate {
            cost,
            u,
            v,
            ver_u: vert_ver[u],
            ver_v: vert_ver[v],
            pos,
        }
    };

    let mut heap = BinaryHeap::with_capacity(edge_cnt.len() * 2);
    for &(u, v) in edge_cnt.keys() {
        heap.push(make_candidate(
            u,
            v,
            &verts,
            &tris,
            &tri_alive,
            &vert_tris,
            &quadrics,
            &vert_ver,
            &is_boundary_vert,
            &is_mat_seam,
        ));
    }

    let mut alive_tris = nt;
    while alive_tris > target_tris {
        let Some(cand) = heap.pop() else { break };
        let u = cand.u;
        let v = cand.v;
        if !vert_alive[u] || !vert_alive[v] || u == v {
            continue;
        }
        if cand.ver_u != vert_ver[u] || cand.ver_v != vert_ver[v] {
            continue;
        }

        // Link condition check: for manifold preservation, vertices shared by u and v's 1-rings
        // must ONLY be the opposite vertices of triangles containing edge (u, v).
        let mut u_nbrs: HashSet<usize> = HashSet::new();
        let mut v_nbrs: HashSet<usize> = HashSet::new();
        let mut shared_tris: Vec<usize> = Vec::new();
        for &ti in &vert_tris[u] {
            if !tri_alive[ti] {
                continue;
            }
            let t = tris[ti];
            let has_v = t[0] == v || t[1] == v || t[2] == v;
            if has_v {
                shared_tris.push(ti);
            }
            for &x in &t {
                if x != u {
                    u_nbrs.insert(x);
                }
            }
        }
        if shared_tris.is_empty() || shared_tris.len() > 2 {
            continue;
        }
        for &ti in &vert_tris[v] {
            if !tri_alive[ti] {
                continue;
            }
            for &x in &tris[ti] {
                if x != v {
                    v_nbrs.insert(x);
                }
            }
        }
        let common_nbrs = u_nbrs.intersection(&v_nbrs).count();
        if common_nbrs != shared_tris.len() {
            continue;
        }

        // Check normal flip / fold-over on all surviving adjacent triangles
        let mut flip = false;
        for &ti in vert_tris[u].iter().chain(vert_tris[v].iter()) {
            if !tri_alive[ti] || shared_tris.contains(&ti) {
                continue;
            }
            let t = tris[ti];
            let old_n = (verts[t[1]] - verts[t[0]])
                .cross(verts[t[2]] - verts[t[0]])
                .norm();
            let p0 = if t[0] == u || t[0] == v {
                cand.pos
            } else {
                verts[t[0]]
            };
            let p1 = if t[1] == u || t[1] == v {
                cand.pos
            } else {
                verts[t[1]]
            };
            let p2 = if t[2] == u || t[2] == v {
                cand.pos
            } else {
                verts[t[2]]
            };
            let new_cross = (p1 - p0).cross(p2 - p0);
            let new_len = new_cross.len();
            if new_len < 2e-9 || (new_cross / new_len).dot(old_n) < 0.2 {
                flip = true;
                break;
            }
        }
        if flip {
            continue;
        }

        // Commit collapse: merge v into u at cand.pos
        if keep_colors {
            for k in 0..4 {
                colors[u][k] = 0.5 * (colors[u][k] + colors[v][k]);
            }
        }
        verts[u] = cand.pos;
        quadrics[u] = quadrics[u].add(&quadrics[v]);
        is_boundary_vert[u] = is_boundary_vert[u] || is_boundary_vert[v];
        is_mat_seam[u] = is_mat_seam[u] || is_mat_seam[v];
        vert_alive[v] = false;
        vert_ver[u] = vert_ver[u].wrapping_add(1);

        for &ti in &shared_tris {
            if tri_alive[ti] {
                tri_alive[ti] = false;
                alive_tris -= 1;
            }
        }

        let v_list = std::mem::take(&mut vert_tris[v]);
        for ti in v_list {
            if !tri_alive[ti] {
                continue;
            }
            for idx in tris[ti].iter_mut() {
                if *idx == v {
                    *idx = u;
                }
            }
            if tris[ti][0] == tris[ti][1]
                || tris[ti][1] == tris[ti][2]
                || tris[ti][2] == tris[ti][0]
            {
                tri_alive[ti] = false;
                alive_tris -= 1;
            } else {
                vert_tris[u].push(ti);
            }
        }
        vert_tris[u].retain(|&ti| tri_alive[ti]);

        // Re-push incident edges of u
        let mut pushed: HashSet<usize> = HashSet::new();
        for &ti in &vert_tris[u] {
            for &w in &tris[ti] {
                if w != u && vert_alive[w] && pushed.insert(w) {
                    let (a, b) = if u < w { (u, w) } else { (w, u) };
                    heap.push(make_candidate(
                        a,
                        b,
                        &verts,
                        &tris,
                        &tri_alive,
                        &vert_tris,
                        &quadrics,
                        &vert_ver,
                        &is_boundary_vert,
                        &is_mat_seam,
                    ));
                }
            }
        }
    }

    let mut out_tris = Vec::with_capacity(alive_tris);
    let mut out_mats = if keep_mats {
        Vec::with_capacity(alive_tris)
    } else {
        Vec::new()
    };
    let mut out_parts = if keep_parts {
        Vec::with_capacity(alive_tris)
    } else {
        Vec::new()
    };
    for (ti, t) in tris.into_iter().enumerate() {
        if tri_alive[ti] {
            out_tris.push(t);
            if keep_mats {
                out_mats.push(tri_mat[ti]);
            }
            if keep_parts {
                out_parts.push(tri_part[ti]);
            }
        }
    }
    mesh.verts = verts;
    mesh.tris = out_tris;
    mesh.uvs.clear(); // UVs should be re-packed after decimation
    mesh.tri_mat = out_mats;
    mesh.tri_part = out_parts;
    mesh.colors = colors;
    compact_unused_verts(mesh);
}
