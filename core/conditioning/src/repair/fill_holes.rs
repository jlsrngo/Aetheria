//! Hole filling (boundary-loop extraction + ear-clip triangulation).
use crate::math::Vec3;
use crate::mesh::Mesh;
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use super::normals::fix_normals;

/// Extract closed directed boundary loops and triangulate every hole up to `max_edges`
/// via 3D Newell-plane ear clipping (with manifold chord check and centroid-fan fallback)
/// so curved & concave holes close cleanly without self-intersecting spikes.
pub fn fill_holes(mesh: &mut Mesh, max_edges: usize) -> usize {
    let keep_mats = mesh.has_materials();
    let keep_parts = mesh.has_parts();
    let mut directed: HashMap<(usize, usize), usize> = HashMap::with_capacity(mesh.tris.len() * 3);
    let mut edge_mat: HashMap<(usize, usize), u16> = if keep_mats {
        HashMap::with_capacity(mesh.tris.len() * 3)
    } else {
        HashMap::new()
    };
    let mut edge_part: HashMap<(usize, usize), u16> = if keep_parts {
        HashMap::with_capacity(mesh.tris.len() * 3)
    } else {
        HashMap::new()
    };
    let mut existing_edges: HashSet<(usize, usize)> = HashSet::with_capacity(mesh.tris.len() * 2);
    for (ti, &t) in mesh.tris.iter().enumerate() {
        for (u, v) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
            *directed.entry((u, v)).or_insert(0) += 1;
            if keep_mats {
                edge_mat.insert((u, v), mesh.tri_mat[ti]);
            }
            if keep_parts {
                edge_part.insert((u, v), mesh.tri_part[ti]);
            }
            existing_edges.insert(if u < v { (u, v) } else { (v, u) });
        }
    }

    // Every boundary half-edge (u -> v) without twin (v -> u) requires a fill edge (v -> u).
    let mut next_map: HashMap<usize, Vec<usize>> = HashMap::new();
    for (&(u, v), &cnt) in &directed {
        if cnt == 1 && !directed.contains_key(&(v, u)) {
            next_map.entry(v).or_default().push(u);
        }
    }
    for v in next_map.values_mut() {
        v.sort_unstable();
    }

    let mut used_edges: HashSet<(usize, usize)> = HashSet::new();
    let mut holes_filled = 0usize;
    let keep_colors = mesh.has_colors();

    let mut starts: Vec<usize> = next_map.keys().copied().collect();
    starts.sort_unstable();

    for _round in 0..4 {
        let round_start = holes_filled;
        for &start in &starts {
            let Some(cands) = next_map.get(&start) else {
                continue;
            };
            for &first_next in cands {
                if used_edges.contains(&(start, first_next)) {
                    continue;
                }
                let mut loop_verts = vec![start];
                let mut trail_edges = vec![(start, first_next)];
                let mut prev = start;
                let mut cur = first_next;
                used_edges.insert((start, first_next));

                let mut closed = false;
                for _ in 0..max_edges {
                    if let Some(pos) = loop_verts.iter().position(|&v| v == cur) {
                        // Found a guaranteed-simple vertex-disjoint cycle `loop_verts[pos..]`!
                        // Release any prefix edges `0..pos` so another pass closes the remaining branch
                        // of a figure-8 pinch boundary without ever creating a non-manifold centroid fan.
                        for &e in &trail_edges[..pos] {
                            used_edges.remove(&e);
                        }
                        loop_verts = loop_verts[pos..].to_vec();
                        closed = true;
                        break;
                    }
                    loop_verts.push(cur);
                    let Some(nexts) = next_map.get(&cur) else {
                        break;
                    };
                    // At pinch vertices with >1 outgoing boundary edge, choose the smoothest turn
                    let prev_dir = (mesh.verts[cur] - mesh.verts[prev]).norm();
                    let best_next = nexts
                        .iter()
                        .copied()
                        .filter(|&nv| !used_edges.contains(&(cur, nv)))
                        .max_by(|&a, &b| {
                            let da = (mesh.verts[a] - mesh.verts[cur]).norm().dot(prev_dir);
                            let db = (mesh.verts[b] - mesh.verts[cur]).norm().dot(prev_dir);
                            da.partial_cmp(&db).unwrap_or(Ordering::Equal)
                        });
                    let Some(nxt) = best_next else { break };
                    used_edges.insert((cur, nxt));
                    trail_edges.push((cur, nxt));
                    prev = cur;
                    cur = nxt;
                }
                if !closed {
                    for &e in &trail_edges {
                        used_edges.remove(&e);
                    }
                    continue;
                }

                if !closed || loop_verts.len() < 3 || loop_verts.len() > max_edges {
                    continue;
                }

                let loop_mat = if keep_mats {
                    edge_mat
                        .get(&(loop_verts[1], loop_verts[0]))
                        .copied()
                        .unwrap_or(0)
                } else {
                    0
                };
                let loop_part = if keep_parts {
                    edge_part
                        .get(&(loop_verts[1], loop_verts[0]))
                        .copied()
                        .unwrap_or(0)
                } else {
                    0
                };

                if loop_verts.len() == 3 {
                    mesh.tris
                        .push([loop_verts[0], loop_verts[1], loop_verts[2]]);
                    if !mesh.uvs.is_empty() {
                        mesh.uvs.push([crate::math::Vec2::ZERO; 3]);
                    }
                    if keep_mats {
                        mesh.tri_mat.push(loop_mat);
                    }
                    if keep_parts {
                        mesh.tri_part.push(loop_part);
                    }
                    holes_filled += 1;
                    continue;
                }

                // Try ear-clipping on best-fit Newell plane (no new vertices, handles concave holes!)
                if let Some(ear_tris) =
                    triangulate_loop_ear_clip(&mesh.verts, &loop_verts, &existing_edges)
                {
                    for tri in ear_tris {
                        for (u, v) in [(tri[0], tri[1]), (tri[1], tri[2]), (tri[2], tri[0])] {
                            existing_edges.insert(if u < v { (u, v) } else { (v, u) });
                        }
                        mesh.tris.push(tri);
                        if !mesh.uvs.is_empty() {
                            mesh.uvs.push([crate::math::Vec2::ZERO; 3]);
                        }
                        if keep_mats {
                            mesh.tri_mat.push(loop_mat);
                        }
                        if keep_parts {
                            mesh.tri_part.push(loop_part);
                        }
                    }
                } else {
                    // Fallback: centroid fan triangulation (guaranteed strictly manifold cap with 0 chords)
                    let mut sum = Vec3::ZERO;
                    let mut col_sum = [0.0f32; 4];
                    for &vi in &loop_verts {
                        sum = sum + mesh.verts[vi];
                        if keep_colors {
                            for k in 0..4 {
                                col_sum[k] += mesh.colors[vi][k];
                            }
                        }
                    }
                    let center = sum / (loop_verts.len() as f64);
                    let c_idx = mesh.verts.len();
                    mesh.verts.push(center);
                    if keep_colors {
                        let inv_m = 1.0 / loop_verts.len() as f32;
                        mesh.colors.push([
                            col_sum[0] * inv_m,
                            col_sum[1] * inv_m,
                            col_sum[2] * inv_m,
                            col_sum[3] * inv_m,
                        ]);
                    }
                    let m = loop_verts.len();
                    for k in 0..m {
                        let v0 = loop_verts[k];
                        let v1 = loop_verts[(k + 1) % m];
                        mesh.tris.push([v0, v1, c_idx]);
                        if !mesh.uvs.is_empty() {
                            mesh.uvs.push([crate::math::Vec2::ZERO; 3]);
                        }
                        if keep_mats {
                            mesh.tri_mat.push(loop_mat);
                        }
                        if keep_parts {
                            mesh.tri_part.push(loop_part);
                        }
                    }
                }
                holes_filled += 1;
            }
        }
        if holes_filled == round_start {
            break;
        }
    }

    if holes_filled > 0 {
        fix_normals(mesh);
    }
    holes_filled
}

fn triangulate_loop_ear_clip(
    verts: &[Vec3],
    loop_verts: &[usize],
    existing_edges: &HashSet<(usize, usize)>,
) -> Option<Vec<[usize; 3]>> {
    let m = loop_verts.len();
    if m < 3 {
        return None;
    }
    // Reject loops with repeated vertices (figure-8 pinch loops need centroid or split)
    let mut uniq = HashSet::with_capacity(m);
    for &vi in loop_verts {
        if !uniq.insert(vi) {
            return None;
        }
    }

    // Best-fit plane normal via Newell's method
    let mut n = Vec3::ZERO;
    for i in 0..m {
        let a = verts[loop_verts[i]];
        let b = verts[loop_verts[(i + 1) % m]];
        n.x += (a.y - b.y) * (a.z + b.z);
        n.y += (a.z - b.z) * (a.x + b.x);
        n.z += (a.x - b.x) * (a.y + b.y);
    }
    if n.len_sq() < 1e-12 {
        return None;
    }
    n = n.norm();
    let up = if n.z.abs() < 0.9 {
        Vec3::new(0.0, 0.0, 1.0)
    } else {
        Vec3::new(1.0, 0.0, 0.0)
    };
    let u_ax = up.cross(n).norm();
    let v_ax = n.cross(u_ax).norm();

    let mut pts2: Vec<(f64, f64)> = loop_verts
        .iter()
        .map(|&vi| (verts[vi].dot(u_ax), verts[vi].dot(v_ax)))
        .collect();

    // Ensure positive (CCW) 2D signed area for ear test
    let mut area2 = 0.0;
    for i in 0..m {
        let (x0, y0) = pts2[i];
        let (x1, y1) = pts2[(i + 1) % m];
        area2 += x0 * y1 - x1 * y0;
    }
    if area2.abs() < 1e-10 {
        return None;
    }
    if area2 < 0.0 {
        for p in &mut pts2 {
            p.1 = -p.1;
        }
    }

    let cross2 = |a: (f64, f64), b: (f64, f64), c: (f64, f64)| -> f64 {
        (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0)
    };
    let pt_in_tri = |p: (f64, f64), a: (f64, f64), b: (f64, f64), c: (f64, f64)| -> bool {
        let c1 = cross2(a, b, p);
        let c2 = cross2(b, c, p);
        let c3 = cross2(c, a, p);
        c1 >= -1e-9 && c2 >= -1e-9 && c3 >= -1e-9
    };

    let mut poly: Vec<usize> = (0..m).collect();
    let mut out_tris: Vec<[usize; 3]> = Vec::with_capacity(m - 2);
    let mut chord_set: HashSet<(usize, usize)> = existing_edges.clone();

    while poly.len() > 3 {
        let len = poly.len();
        let mut best_ear: Option<(usize, f64)> = None;

        for i in 0..len {
            let ip = poly[(i + len - 1) % len];
            let ic = poly[i];
            let inx = poly[(i + 1) % len];

            let vp = loop_verts[ip];
            let vc = loop_verts[ic];
            let vn = loop_verts[inx];

            // Disallow creating a chord edge that already exists in the mesh (would create NM edge!)
            let chord = if vp < vn { (vp, vn) } else { (vn, vp) };
            if chord_set.contains(&chord) {
                continue;
            }

            let a = pts2[ip];
            let b = pts2[ic];
            let c = pts2[inx];
            let cr = cross2(a, b, c);
            if cr <= 1e-9 {
                continue; // Reflex or collinear vertex
            }

            // Ensure no other polygon vertex lies inside ear (a, b, c)
            let mut empty = true;
            for &other in &poly {
                if other == ip || other == ic || other == inx {
                    continue;
                }
                if pt_in_tri(pts2[other], a, b, c) {
                    empty = false;
                    break;
                }
            }
            if !empty {
                continue;
            }

            // Prefer short chords with good triangle aspect ratio in 3D
            let e_ab = verts[vc] - verts[vp];
            let e_bc = verts[vn] - verts[vc];
            let e_ca = verts[vp] - verts[vn];
            let area3 = 0.5 * e_ab.cross(verts[vn] - verts[vp]).len();
            let perim2 = e_ab.len_sq() + e_bc.len_sq() + e_ca.len_sq();
            if area3 < 1e-10 {
                continue;
            }
            let score = area3 / perim2.max(1e-12);
            if best_ear.map_or(true, |(_, bs)| score > bs) {
                best_ear = Some((i, score));
            }
        }

        let Some((ear_i, _)) = best_ear else {
            return None; // Fall back to centroid fan
        };
        let ip = poly[(ear_i + len - 1) % len];
        let ic = poly[ear_i];
        let inx = poly[(ear_i + 1) % len];
        let vp = loop_verts[ip];
        let vc = loop_verts[ic];
        let vn = loop_verts[inx];
        out_tris.push([vp, vc, vn]);
        let chord = if vp < vn { (vp, vn) } else { (vn, vp) };
        chord_set.insert(chord);
        poly.remove(ear_i);
    }

    if poly.len() == 3 {
        let tri = [
            loop_verts[poly[0]],
            loop_verts[poly[1]],
            loop_verts[poly[2]],
        ];
        let area3 = 0.5
            * (verts[tri[1]] - verts[tri[0]])
                .cross(verts[tri[2]] - verts[tri[0]])
                .len();
        if area3 < 1e-10 {
            return None;
        }
        out_tris.push(tri);
    }
    Some(out_tris)
}
