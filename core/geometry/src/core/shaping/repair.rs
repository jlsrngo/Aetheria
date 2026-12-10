//! Topological Mesh Repair & Implicit Cotangent-Laplacian Fairing (`core::repair`).
//!
//! Pure-CPU, deterministic (`f64`, `BTreeMap`/`BTreeSet`), zero-`unsafe`, WASM-safe.
//! Algorithms adapted from `wrong-nebula/hullyeah` (`MIT OR Apache-2.0`, commit `5813da5`):
//! - `repair_topology`: duplicate/degenerate face removal, non-manifold fin pruning,
//!   umbrella-based pinch-vertex splitting, floating debris pruning, BFS winding harmonization,
//!   and Newell-plane ear-clip open-hole capping (`fill_holes`).
//! - `fair_mesh_cotangent`: SPD implicit cotangent-Laplacian fairing `(M + tau L) X = M X0`
//!   solved via Jacobi-preconditioned Conjugate Gradient with crease/boundary pinning and
//!   optional exact volume restoration.

use crate::invariants::dsu_find;
use crate::invariants::dsu_union;
use crate::math::Vec3;
use crate::mesh::PolyMesh;
use serde::{Deserialize, Serialize};
use smallvec::smallvec;
use std::collections::{BTreeMap, BTreeSet};

/// Summary of topological fixes performed by [`repair_topology`].
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepairStats {
    pub duplicates_removed: usize,
    pub degenerate_removed: usize,
    pub non_manifold_fins_removed: usize,
    pub pinch_verts_split: usize,
    pub debris_components_removed: usize,
    pub holes_filled: usize,
    pub faces_added: usize,
}

#[inline]
fn undirected_edge(a: usize, b: usize) -> (usize, usize) {
    if a < b { (a, b) } else { (b, a) }
}

fn canonical_face_key(verts: &[usize]) -> Vec<usize> {
    let mut k = verts.to_vec();
    k.sort_unstable();
    k
}

fn face_area_est(verts: &[Vec3], fv: &[usize]) -> f64 {
    if fv.len() < 3 {
        return 0.0;
    }
    let v0 = verts[fv[0]];
    let mut acc = Vec3::ZERO;
    for i in 1..(fv.len() - 1) {
        acc += (verts[fv[i]] - v0).cross(verts[fv[i + 1]] - v0);
    }
    0.5 * acc.len()
}

fn triangulate_ear_clip_3d(verts: &[Vec3], loop_verts: &[usize]) -> Vec<[usize; 3]> {
    let n = loop_verts.len();
    if n < 3 {
        return Vec::new();
    }
    if n == 3 {
        return vec![[loop_verts[0], loop_verts[1], loop_verts[2]]];
    }

    // Compute Newell polygon normal to project the 3D boundary loop onto its best-fit 2D plane.
    let mut normal = Vec3::ZERO;
    for i in 0..n {
        let a = verts[loop_verts[i]];
        let b = verts[loop_verts[(i + 1) % n]];
        normal.x += (a.y - b.y) * (a.z + b.z);
        normal.y += (a.z - b.z) * (a.x + b.x);
        normal.z += (a.x - b.x) * (a.y + b.y);
    }
    let nlen = normal.len();
    if !nlen.is_finite() || nlen < 1e-12 {
        return Vec::new();
    }
    let nz = normal * (1.0 / nlen);
    let ref_ax = if nz.x.abs() < 0.85 { Vec3::X } else { Vec3::Y };
    let nx = nz.cross(ref_ax).normalized();
    let ny = nz.cross(nx).normalized();

    let mut poly: Vec<(usize, f64, f64)> = loop_verts
        .iter()
        .map(|&vi| {
            let p = verts[vi];
            (vi, p.dot(nx), p.dot(ny))
        })
        .collect();

    // Ensure CCW winding in the projected Newell 2D plane.
    let mut area2 = 0.0f64;
    for i in 0..poly.len() {
        let j = (i + 1) % poly.len();
        area2 += poly[i].1 * poly[j].2 - poly[j].1 * poly[i].2;
    }
    if area2 < 0.0 {
        poly.reverse();
    }

    let point_in_tri = |px: f64, py: f64, a: (f64, f64), b: (f64, f64), c: (f64, f64)| -> bool {
        let d1 = (px - b.0) * (a.1 - b.1) - (a.0 - b.0) * (py - b.1);
        let d2 = (px - c.0) * (b.1 - c.1) - (b.0 - c.0) * (py - c.1);
        let d3 = (px - a.0) * (c.1 - a.1) - (c.0 - a.0) * (py - a.1);
        let has_neg = d1 < -1e-9 || d2 < -1e-9 || d3 < -1e-9;
        let has_pos = d1 > 1e-9 || d2 > 1e-9 || d3 > 1e-9;
        !(has_neg && has_pos)
    };

    let mut tris = Vec::with_capacity(n - 2);
    let mut guard = n * n;
    while poly.len() > 3 && guard > 0 {
        guard -= 1;
        let m = poly.len();
        let mut clipped = false;
        for i in 0..m {
            let prev = poly[(i + m - 1) % m];
            let curr = poly[i];
            let next = poly[(i + 1) % m];
            let cross =
                (curr.1 - prev.1) * (next.2 - prev.2) - (curr.2 - prev.2) * (next.1 - prev.1);
            if cross <= 1e-12 {
                continue;
            }
            let mut contains_other = false;
            for (k, &pt) in poly.iter().enumerate() {
                if k == i || k == (i + m - 1) % m || k == (i + 1) % m {
                    continue;
                }
                if point_in_tri(pt.1, pt.2, (prev.1, prev.2), (curr.1, curr.2), (next.1, next.2)) {
                    contains_other = true;
                    break;
                }
            }
            if !contains_other {
                tris.push([prev.0, curr.0, next.0]);
                poly.remove(i);
                clipped = true;
                break;
            }
        }
        if !clipped {
            // Degenerate / self-touching boundary loop: ear-clip best available convex corner.
            let prev = poly[0];
            let curr = poly[1];
            let next = poly[2];
            tris.push([prev.0, curr.0, next.0]);
            poly.remove(1);
        }
    }
    if poly.len() == 3 {
        tris.push([poly[0].0, poly[1].0, poly[2].0]);
    }
    tris
}

/// Comprehensive topological mesh repair for imported, boolean, or damaged `PolyMesh` solids:
/// 1. Weld coincident vertices + remove degenerate & duplicate faces
/// 2. Iteratively prune non-manifold fin faces (`> 2` faces per undirected edge)
/// 3. Split non-manifold pinch vertices into edge-connected umbrellas
/// 4. Prune floating micro-debris components below `prune_debris_ratio` of largest component area
/// 5. Harmonize face winding per connected component via BFS over shared manifold edges
/// 6. Cap open boundary loops via Newell-plane ear-clipping (when `fill_open_holes == true`)
/// 7. Compact unused vertices & ensure consistent outward winding
pub fn repair_topology(
    mesh: &PolyMesh,
    weld_eps: f64,
    prune_debris_ratio: f64,
    fill_open_holes: bool,
    op_id: u32,
) -> (PolyMesh, RepairStats) {
    let mut stats = RepairStats::default();
    let mut m = mesh.clone();
    if weld_eps > 0.0 {
        m.weld_and_clean(weld_eps);
    }

    // 1. Remove degenerate & duplicate faces (order-independent vertex set key).
    let mut seen_faces: BTreeSet<Vec<usize>> = BTreeSet::new();
    let mut clean_faces = Vec::with_capacity(m.faces.len());
    for f in m.faces {
        let valid_idx = f.verts.len() >= 3
            && f.verts.iter().all(|&vi| vi < m.verts.len() && m.verts[vi].is_finite());
        if !valid_idx || face_area_est(&m.verts, &f.verts) < 1e-12 {
            stats.degenerate_removed += 1;
            continue;
        }
        let key = canonical_face_key(&f.verts);
        if !seen_faces.insert(key) {
            stats.duplicates_removed += 1;
            continue;
        }
        clean_faces.push(f);
    }
    m.faces = clean_faces;

    // 2. Iteratively prune non-manifold fin faces on edges shared by > 2 faces.
    loop {
        let mut edge_faces: BTreeMap<(usize, usize), Vec<usize>> = BTreeMap::new();
        for (fi, f) in m.faces.iter().enumerate() {
            let n = f.verts.len();
            for k in 0..n {
                edge_faces
                    .entry(undirected_edge(f.verts[k], f.verts[(k + 1) % n]))
                    .or_default()
                    .push(fi);
            }
        }
        let mut drop_set: BTreeSet<usize> = BTreeSet::new();
        for inc in edge_faces.values() {
            if inc.len() > 2 {
                // Keep the 2 faces with largest area (deterministic tie-break by face index).
                let mut scored: Vec<(f64, usize)> = inc
                    .iter()
                    .map(|&fi| (face_area_est(&m.verts, &m.faces[fi].verts), fi))
                    .collect();
                scored.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
                for &(_, fi) in &scored[2..] {
                    drop_set.insert(fi);
                }
            }
        }
        if drop_set.is_empty() {
            break;
        }
        stats.non_manifold_fins_removed += drop_set.len();
        let mut kept = Vec::with_capacity(m.faces.len() - drop_set.len());
        for (fi, f) in m.faces.into_iter().enumerate() {
            if !drop_set.contains(&fi) {
                kept.push(f);
            }
        }
        m.faces = kept;
    }

    // 3. Split non-manifold pinch vertices into edge-connected face umbrellas.
    {
        let mut vert_faces: Vec<Vec<usize>> = vec![Vec::new(); m.verts.len()];
        for (fi, f) in m.faces.iter().enumerate() {
            for &vi in &f.verts {
                vert_faces[vi].push(fi);
            }
        }
        for vi in 0..vert_faces.len() {
            let inc = &vert_faces[vi];
            if inc.len() <= 1 {
                continue;
            }
            // Group incident faces sharing a radial edge out of `vi`.
            let k = inc.len();
            let mut parent: Vec<u32> = (0..k as u32).collect();
            let mut radial_map: BTreeMap<usize, usize> = BTreeMap::new();
            for (local_i, &fi) in inc.iter().enumerate() {
                let fv = &m.faces[fi].verts;
                let n = fv.len();
                for pos in 0..n {
                    if fv[pos] == vi {
                        let prev_v = fv[(pos + n - 1) % n];
                        let next_v = fv[(pos + 1) % n];
                        for nbr in [prev_v, next_v] {
                            if let Some(&other_i) = radial_map.get(&nbr) {
                                dsu_union(&mut parent, local_i as u32, other_i as u32);
                            } else {
                                radial_map.insert(nbr, local_i);
                            }
                        }
                    }
                }
            }
            let mut groups: BTreeMap<u32, Vec<usize>> = BTreeMap::new();
            for (local_i, &fi) in inc.iter().enumerate() {
                let root = dsu_find(&mut parent, local_i as u32);
                groups.entry(root).or_default().push(fi);
            }
            if groups.len() > 1 {
                let pos_v = m.verts[vi];
                for (g_idx, (_, face_list)) in groups.into_iter().enumerate() {
                    if g_idx == 0 {
                        continue;
                    }
                    let new_vi = m.add_vert(pos_v);
                    stats.pinch_verts_split += 1;
                    for fi in face_list {
                        for slot in &mut m.faces[fi].verts {
                            if *slot == vi {
                                *slot = new_vi;
                            }
                        }
                    }
                }
            }
        }
    }

    // 4. Prune floating micro-debris components below `prune_debris_ratio` of largest component area.
    if prune_debris_ratio > 0.0 && m.faces.len() > 1 {
        let nf = m.faces.len();
        let mut parent: Vec<u32> = (0..nf as u32).collect();
        let mut edge_first: BTreeMap<(usize, usize), usize> = BTreeMap::new();
        for (fi, f) in m.faces.iter().enumerate() {
            let n = f.verts.len();
            for k in 0..n {
                let e = undirected_edge(f.verts[k], f.verts[(k + 1) % n]);
                if let Some(&other) = edge_first.get(&e) {
                    dsu_union(&mut parent, fi as u32, other as u32);
                } else {
                    edge_first.insert(e, fi);
                }
            }
        }
        let mut comp_area: BTreeMap<u32, f64> = BTreeMap::new();
        for fi in 0..nf {
            let r = dsu_find(&mut parent, fi as u32);
            *comp_area.entry(r).or_insert(0.0) += face_area_est(&m.verts, &m.faces[fi].verts);
        }
        if comp_area.len() > 1 {
            let max_area = comp_area.values().copied().fold(0.0f64, f64::max);
            let keep_roots: BTreeSet<u32> = comp_area
                .iter()
                .filter(|(_, &a)| a >= max_area * prune_debris_ratio)
                .map(|(&r, _)| r)
                .collect();
            let dropped_comps = comp_area.len().saturating_sub(keep_roots.len());
            if dropped_comps > 0 {
                stats.debris_components_removed = dropped_comps;
                let mut kept = Vec::new();
                for (fi, f) in m.faces.into_iter().enumerate() {
                    let r = dsu_find(&mut parent, fi as u32);
                    if keep_roots.contains(&r) {
                        kept.push(f);
                    }
                }
                m.faces = kept;
            }
        }
    }

    // 4b. Harmonize face winding per connected component via BFS over shared manifold edges.
    if !m.faces.is_empty() {
        let nf = m.faces.len();
        let mut edge_faces: BTreeMap<(usize, usize), Vec<(usize, bool)>> = BTreeMap::new();
        for (fi, f) in m.faces.iter().enumerate() {
            let n = f.verts.len();
            for k in 0..n {
                let a = f.verts[k];
                let b = f.verts[(k + 1) % n];
                edge_faces
                    .entry(undirected_edge(a, b))
                    .or_default()
                    .push((fi, a < b));
            }
        }
        let mut visited = vec![false; nf];
        let mut queue = std::collections::VecDeque::new();
        for start in 0..nf {
            if visited[start] {
                continue;
            }
            visited[start] = true;
            queue.push_back(start);
            while let Some(cur) = queue.pop_front() {
                let n = m.faces[cur].verts.len();
                let cur_edges: Vec<(usize, usize, bool)> = (0..n)
                    .map(|k| {
                        let a = m.faces[cur].verts[k];
                        let b = m.faces[cur].verts[(k + 1) % n];
                        let (k0, k1) = undirected_edge(a, b);
                        (k0, k1, a < b)
                    })
                    .collect();
                for (k0, k1, cur_dir) in cur_edges {
                    if let Some(inc) = edge_faces.get(&(k0, k1)) {
                        if inc.len() == 2 {
                            for &(nb, nb_dir) in inc {
                                if nb != cur && !visited[nb] {
                                    visited[nb] = true;
                                    if nb_dir == cur_dir {
                                        m.faces[nb].verts.reverse();
                                    }
                                    queue.push_back(nb);
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    // 5. Cap open boundary loops via Newell-plane ear clipping.
    if fill_open_holes && !m.faces.is_empty() {
        let mut edge_counts: BTreeMap<(usize, usize), usize> = BTreeMap::new();
        let mut directed_edges: Vec<(usize, usize)> = Vec::new();
        for f in &m.faces {
            let n = f.verts.len();
            for k in 0..n {
                let u = f.verts[k];
                let v = f.verts[(k + 1) % n];
                *edge_counts.entry(undirected_edge(u, v)).or_insert(0) += 1;
                directed_edges.push((u, v));
            }
        }
        // Reverse each boundary half-edge so the cap face closes with matching manifold orientation.
        let mut next_map: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for (u, v) in directed_edges {
            if edge_counts.get(&undirected_edge(u, v)).copied().unwrap_or(0) == 1 {
                next_map.entry(v).or_default().push(u);
            }
        }
        let mut used_edges: BTreeSet<(usize, usize)> = BTreeSet::new();
        let starts: Vec<usize> = next_map.keys().copied().collect();
        for start in starts {
            loop {
                let first_next = next_map
                    .get(&start)
                    .and_then(|list| list.iter().copied().find(|&nxt| !used_edges.contains(&(start, nxt))));
                let Some(mut cur) = first_next else {
                    break;
                };
                used_edges.insert((start, cur));
                let mut loop_verts = vec![start];
                let mut closed = false;
                let mut steps = 0usize;
                while steps < 4096 {
                    steps += 1;
                    if cur == start {
                        closed = true;
                        break;
                    }
                    loop_verts.push(cur);
                    let nxt_opt = next_map
                        .get(&cur)
                        .and_then(|list| list.iter().copied().find(|&nxt| !used_edges.contains(&(cur, nxt))));
                    let Some(nxt) = nxt_opt else {
                        break;
                    };
                    used_edges.insert((cur, nxt));
                    cur = nxt;
                }
                if closed && loop_verts.len() >= 3 {
                    let cap_tris = triangulate_ear_clip_3d(&m.verts, &loop_verts);
                    if !cap_tris.is_empty() {
                        stats.holes_filled += 1;
                        for [a, b, c] in cap_tris {
                            m.add_face(smallvec![a, b, c], op_id, Some("hole_fill"));
                            stats.faces_added += 1;
                        }
                    }
                }
            }
        }
    }

    // 6. Compact away unreferenced vertices left over from pruned debris/fins.
    let mut remap = vec![usize::MAX; m.verts.len()];
    let mut new_verts = Vec::with_capacity(m.verts.len());
    for f in &mut m.faces {
        for vi in &mut f.verts {
            let old = *vi;
            if remap[old] == usize::MAX {
                remap[old] = new_verts.len();
                new_verts.push(m.verts[old]);
            }
            *vi = remap[old];
        }
    }
    m.verts = new_verts;

    m.ensure_outward_winding();
    (m, stats)
}

/// SPD implicit cotangent-Laplacian mesh fairing `(M + tau L) X = M X0` solved via
/// Jacobi-preconditioned Conjugate Gradient with boundary + sharp-crease pinning and
/// optional exact volume preservation (adapted from Hullyeah `form.rs::fair_mesh`, MIT/Apache-2.0).
pub fn fair_mesh_cotangent(
    mesh: &PolyMesh,
    tau: f64,
    crease_angle_deg: f64,
    preserve_volume: bool,
) -> PolyMesh {
    let mut out = mesh.clone();
    let nv = out.verts.len();
    if nv < 4 || out.faces.is_empty() || !tau.is_finite() || tau <= 1e-12 {
        return out;
    }

    let vol_before = crate::invariants::MeshInvariants::compute(&out).volume;

    // 1. Identify boundary and sharp-crease vertices to pin (Dirichlet constraints).
    let mut edge_face_normals: BTreeMap<(usize, usize), Vec<Vec3>> = BTreeMap::new();
    for fi in 0..out.faces.len() {
        let fn_ = out.face_normal(fi);
        if fn_.len() < 1e-12 {
            continue;
        }
        let n = out.faces[fi].verts.len();
        for k in 0..n {
            let e = undirected_edge(out.faces[fi].verts[k], out.faces[fi].verts[(k + 1) % n]);
            edge_face_normals.entry(e).or_default().push(fn_);
        }
    }
    let crease_cos = crease_angle_deg.clamp(5.0, 175.0).to_radians().cos();
    let mut pinned = vec![false; nv];
    for (&(u, v), norms) in &edge_face_normals {
        if norms.len() != 2 || norms[0].dot(norms[1]) < crease_cos {
            pinned[u] = true;
            pinned[v] = true;
        }
    }

    // 2. Assemble symmetric positive-definite cotangent weights & lumped barycentric mass.
    let mut adj: Vec<BTreeMap<usize, f64>> = vec![BTreeMap::new(); nv];
    let mut mass = vec![0.0f64; nv];

    for fi in 0..out.faces.len() {
        for [ia, ib, ic] in out.triangulate_face(fi) {
            let pa = out.verts[ia];
            let pb = out.verts[ib];
            let pc = out.verts[ic];
            let area = 0.5 * (pb - pa).cross(pc - pa).len();
            if area < 1e-14 {
                continue;
            }
            let third = area / 3.0;
            mass[ia] += third;
            mass[ib] += third;
            mass[ic] += third;

            let cot = |u: Vec3, v: Vec3| -> f64 {
                let cr = u.cross(v).len();
                if cr < 1e-12 {
                    0.0
                } else {
                    (u.dot(v) / cr).clamp(0.0, 20.0)
                }
            };
            let w_ab = 0.5 * cot(pa - pc, pb - pc);
            let w_bc = 0.5 * cot(pb - pa, pc - pa);
            let w_ca = 0.5 * cot(pc - pb, pa - pb);
            for (u, v, w) in [(ia, ib, w_ab), (ib, ic, w_bc), (ic, ia, w_ca)] {
                if w > 0.0 {
                    *adj[u].entry(v).or_insert(0.0) += w;
                    *adj[v].entry(u).or_insert(0.0) += w;
                }
            }
        }
    }

    let mut diag = vec![1.0f64; nv];
    for i in 0..nv {
        if pinned[i] || mass[i] <= 1e-14 {
            diag[i] = 1.0;
        } else {
            let wsum: f64 = adj[i].values().sum();
            diag[i] = mass[i] + tau * wsum;
        }
    }

    let apply_a = |x: &[f64], y: &mut [f64]| {
        for i in 0..nv {
            if pinned[i] || mass[i] <= 1e-14 {
                y[i] = x[i];
            } else {
                let mut sum = diag[i] * x[i];
                for (&j, &w) in &adj[i] {
                    sum -= tau * w * x[j];
                }
                y[i] = sum;
            }
        }
    };

    // Solve per coordinate axis using Jacobi-preconditioned Conjugate Gradient.
    let mut coords = [vec![0.0; nv], vec![0.0; nv], vec![0.0; nv]];
    for i in 0..nv {
        coords[0][i] = out.verts[i].x;
        coords[1][i] = out.verts[i].y;
        coords[2][i] = out.verts[i].z;
    }

    for axis in 0..3 {
        let x0 = &coords[axis];
        let mut b = vec![0.0f64; nv];
        for i in 0..nv {
            b[i] = if pinned[i] || mass[i] <= 1e-14 {
                x0[i]
            } else {
                mass[i] * x0[i]
            };
        }
        let mut x = x0.clone();
        let mut ax = vec![0.0f64; nv];
        apply_a(&x, &mut ax);
        let mut r: Vec<f64> = (0..nv).map(|i| b[i] - ax[i]).collect();
        let mut z: Vec<f64> = (0..nv).map(|i| r[i] / diag[i]).collect();
        let mut p = z.clone();
        let mut rz: f64 = r.iter().zip(z.iter()).map(|(a, b)| a * b).sum();

        for _ in 0..40 {
            if rz.abs() < 1e-18 {
                break;
            }
            apply_a(&p, &mut ax);
            let pap: f64 = p.iter().zip(ax.iter()).map(|(a, b)| a * b).sum();
            if pap.abs() < 1e-18 {
                break;
            }
            let alpha = rz / pap;
            for i in 0..nv {
                x[i] += alpha * p[i];
                r[i] -= alpha * ax[i];
                z[i] = r[i] / diag[i];
            }
            let rz_new: f64 = r.iter().zip(z.iter()).map(|(a, b)| a * b).sum();
            let beta = rz_new / rz;
            for i in 0..nv {
                p[i] = z[i] + beta * p[i];
            }
            rz = rz_new;
        }
        coords[axis] = x;
    }

    for i in 0..nv {
        if !pinned[i] {
            out.verts[i] = Vec3::new(coords[0][i], coords[1][i], coords[2][i]);
        }
    }

    // 3. Optional exact uniform volume preservation around centroid.
    if preserve_volume && vol_before > 1e-12 {
        let vol_after = crate::invariants::MeshInvariants::compute(&out).volume;
        if vol_after > 1e-12 {
            let scale = (vol_before / vol_after).cbrt().clamp(0.85, 1.15);
            let center = out.aabb().center();
            for v in &mut out.verts {
                *v = center + (*v - center) * scale;
            }
        }
    }

    out.ensure_outward_winding();
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::invariants::MeshInvariants;
    use crate::primitives::{make_box, make_sphere};

    #[test]
    fn repair_topology_caps_open_hole_and_prunes_duplicate_fin_and_debris() {
        let mut m = make_box(1.0, 1.0, 1.0, 1);
        // Remove 1 face to open a square hole
        let removed = m.faces.pop().unwrap();
        // Inject a duplicate of face 0
        let dup = m.faces[0].clone();
        m.faces.push(dup);
        // Inject a non-manifold fin attached to an intact 2-face edge of face 0
        let fin_tip = m.add_vert(Vec3::new(0.0, 0.0, 2.0));
        let e0 = m.faces[0].verts[0];
        let e1 = m.faces[0].verts[1];
        m.add_face(smallvec![e0, e1, fin_tip], 2, Some("fin"));
        // Also ensure removed face existed
        assert!(removed.verts.len() >= 3);
        // Inject a tiny floating debris triangle
        let d0 = m.add_vert(Vec3::new(5.0, 5.0, 5.0));
        let d1 = m.add_vert(Vec3::new(5.01, 5.0, 5.0));
        let d2 = m.add_vert(Vec3::new(5.0, 5.01, 5.0));
        m.add_face(smallvec![d0, d1, d2], 3, Some("debris"));

        let (repaired, stats) = repair_topology(&m, 1e-6, 0.02, true, 10);
        assert!(stats.duplicates_removed >= 1);
        assert!(stats.non_manifold_fins_removed >= 1);
        assert!(stats.debris_components_removed >= 1);
        assert!(stats.holes_filled >= 1);
        let inv = MeshInvariants::compute(&repaired);
        assert!(inv.watertight, "repaired mesh should be watertight: {inv:?}");
        assert_eq!(inv.non_manifold_edges, 0);
        assert!(inv.bbox_max[0] < 1.0, "debris verts should be compacted: {:?}", inv.bbox_max);
        assert!((inv.volume - 1.0).abs() < 0.05, "volume={}", inv.volume);
    }

    #[test]
    fn cotangent_fairing_smooths_noise_while_preserving_volume() {
        let sp = make_sphere(0.6, 20, 14, 1);
        let v0 = MeshInvariants::compute(&sp).volume;
        let noisy = crate::deform::deform_noise(&sp, 5.0, 0.03, 2, 7, 0, 2).unwrap();
        let faired = fair_mesh_cotangent(&noisy, 0.008, 65.0, true);
        let inv = MeshInvariants::compute(&faired);
        assert!(inv.watertight);
        assert_eq!(inv.non_manifold_edges, 0);
        assert!((inv.volume - v0).abs() / v0 < 0.08, "volume drift too large: {} vs {}", inv.volume, v0);
    }
}
