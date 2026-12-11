//! Quad pairing: candidate evaluation and augmenting-path matching optimization.
use crate::math::Vec3;
use crate::mesh::Mesh;

use super::types::{CandidateEdge, QuadFace, uv_dist_sq, NONE};

#[inline]
pub(crate) fn first_edge_weight(
    u: usize,
    adj: &[[(usize, usize); 3]],
    deg: &[u8],
    cands: &[CandidateEdge],
) -> f64 {
    if deg[u] > 0 {
        cands[adj[u][0].1].weight
    } else {
        0.0
    }
}

#[inline]
pub(crate) fn match_pair(
    u: usize,
    v: usize,
    ei: usize,
    partner: &mut [usize],
    partner_edge: &mut [usize],
) {
    partner[u] = v;
    partner[v] = u;
    partner_edge[u] = ei;
    partner_edge[v] = ei;
}

/// Evaluate whether two opposite-winding triangles sharing edge `{u, v}` form a valid convex quad.
#[allow(clippy::too_many_arguments)]
pub(crate) fn evaluate_candidate(
    mesh: &Mesh,
    t0: usize,
    t1: usize,
    u: usize,
    v: usize,
    max_angle_deg: f64,
    min_corner_deg: f64,
    max_corner_deg: f64,
    has_uvs: bool,
    has_mats: bool,
    has_parts: bool,
    cross_field: Option<&[(Vec3, Vec3)]>,
) -> Option<CandidateEdge> {
    let tri0 = mesh.tris[t0];
    let tri1 = mesh.tris[t1];

    // Locate directed edge `a -> b` in tri0 and opposite edge `b -> a` in tri1.
    let (ka, kb, kc) = find_directed_edge(tri0, u, v)?;
    let a = tri0[ka];
    let b = tri0[kb];
    let c = tri0[kc];

    let (kb1, ka1, kd) = find_exact_directed_edge(tri1, b, a)?;
    let d = tri1[kd];

    // Reject degenerate 2-gon (two triangles sharing 2 edges -> c == d) or duplicate vertices.
    if c == d || a == b || a == c || b == c || a == d || b == d {
        return None;
    }

    // Preserve UV chart seams when UVs are present.
    if has_uvs {
        if uv_dist_sq(mesh.uvs[t0][ka], mesh.uvs[t1][ka1]) > 1e-8
            || uv_dist_sq(mesh.uvs[t0][kb], mesh.uvs[t1][kb1]) > 1e-8
        {
            return None;
        }
    }

    let pa = mesh.verts[a];
    let pb = mesh.verts[b];
    let pc = mesh.verts[c];
    let pd = mesh.verts[d];

    // Triangle normals & areas
    let cr0 = (pb - pa).cross(pc - pa);
    let len0 = cr0.len();
    if len0 < 2e-12 {
        return None;
    }
    let cr1 = (pa - pb).cross(pd - pb);
    let len1 = cr1.len();
    if len1 < 2e-12 {
        return None;
    }
    let n0 = cr0 / len0;
    let n1 = cr1 / len1;

    // Dihedral gate (Kiln Appendix B.1: < 30° default)
    let cos_dih = n0.dot(n1).clamp(-1.0, 1.0);
    let dihedral_deg = cos_dih.acos().to_degrees();
    if dihedral_deg > max_angle_deg {
        return None;
    }

    let nq_raw = cr0 + cr1;
    let nq_len = nq_raw.len();
    if nq_len < 2e-12 {
        return None;
    }
    let nq = nq_raw / nq_len;

    // CCW quad perimeter: [a, d, b, c]
    let pts = [pa, pd, pb, pc];
    let mut corner_angles_deg = [0.0_f64; 4];
    let mut edge_lens = [0.0_f64; 4];

    for k in 0..4 {
        let prev = pts[(k + 3) & 3];
        let curr = pts[k];
        let next = pts[(k + 1) & 3];
        let u_vec = next - curr;
        let v_vec = prev - curr;
        let lu = u_vec.len();
        let lv = v_vec.len();
        if lu < 1e-9 || lv < 1e-9 {
            return None;
        }
        edge_lens[k] = lu;
        // Strict 3D convexity wrt average quad normal
        if u_vec.cross(v_vec).dot(nq) <= 1e-12 {
            return None;
        }
        let cos_a = (u_vec.dot(v_vec) / (lu * lv)).clamp(-1.0, 1.0);
        let ang_deg = cos_a.acos().to_degrees();
        if ang_deg < min_corner_deg || ang_deg > max_corner_deg {
            return None;
        }
        corner_angles_deg[k] = ang_deg;
    }

    // Alternate diagonal (d, c) split must also remain consistently oriented (no foldover under any triangulation)
    let cr_alt0 = (pd - pa).cross(pc - pa);
    let cr_alt1 = (pc - pb).cross(pd - pb);
    if cr_alt0.dot(nq) <= 1e-12 || cr_alt1.dot(nq) <= 1e-12 {
        return None;
    }

    // Distortion score in [0, ~4.0]: strongly prioritizes rectangularity & planarity while
    // keeping weight = 10.0 - distortion strictly > 5.0 so cardinality dominates tie-breaks.
    let angle_dev = corner_angles_deg
        .iter()
        .map(|&a| (a - 90.0).abs())
        .sum::<f64>()
        * 0.25;
    let angle_pen = (angle_dev / 90.0).clamp(0.0, 1.0);
    let dih_pen = (dihedral_deg / max_angle_deg.max(1.0)).clamp(0.0, 1.0);

    let sym0 = edge_lens[0].min(edge_lens[2]) / edge_lens[0].max(edge_lens[2]).max(1e-12);
    let sym1 = edge_lens[1].min(edge_lens[3]) / edge_lens[1].max(edge_lens[3]).max(1e-12);
    let sym_pen = 1.0 - 0.5 * (sym0 + sym1);

    let w0 = 0.5 * (edge_lens[0] + edge_lens[2]);
    let w1 = 0.5 * (edge_lens[1] + edge_lens[3]);
    let aspect = w0.min(w1) / w0.max(w1).max(1e-12);
    let aspect_pen = 1.0 - aspect;

    let diag_shared = (pb - pa).len();
    let diag_alt = (pc - pd).len();
    let diag_pen = 1.0 - (diag_shared / diag_alt.max(1e-12)).min(1.0);

    let field_pen = if let Some(cf) = cross_field {
        let qv = [a, d, b, c];
        let mut dev_sum = 0.0_f64;
        for k in 0..4 {
            let e_dir = (pts[(k + 1) & 3] - pts[k]) / edge_lens[k];
            let (fu, fv) = cf[qv[k]];
            let align = e_dir.dot(fu).abs().max(e_dir.dot(fv).abs()).clamp(0.0, 1.0);
            // 1.0 when perfectly aligned to cross-field (0°/90°), ~0.707 at 45° diagonal
            dev_sum += (1.0 - align) / (1.0 - std::f64::consts::FRAC_1_SQRT_2);
        }
        (dev_sum * 0.25).clamp(0.0, 1.0)
    } else {
        0.0
    };

    let distortion = 1.6 * angle_pen
        + 1.2 * dih_pen
        + 0.6 * sym_pen
        + 0.4 * diag_pen
        + 0.2 * aspect_pen
        + 0.8 * field_pen;
    let weight = (10.0 - distortion).max(1.0);

    let quad = QuadFace {
        verts: [a, d, b, c],
        src_tris: [t0, t1],
        uv_corners: [
            (t0, ka as u8),
            (t1, kd as u8),
            (t0, kb as u8),
            (t0, kc as u8),
        ],
        mat: if has_mats {
            Some(mesh.tri_mat[t0])
        } else {
            None
        },
        part: if has_parts {
            Some(mesh.tri_part[t0])
        } else {
            None
        },
    };

    Some(CandidateEdge {
        t0,
        t1,
        weight,
        quad,
        corner_angles_deg,
        dihedral_deg,
    })
}

/// Find the corner indices `(ka, kb, kc)` where `(tri[ka], tri[kb])` is either `(u, v)` or `(v, u)`.
#[inline]
pub(crate) fn find_directed_edge(
    tri: [usize; 3],
    u: usize,
    v: usize,
) -> Option<(usize, usize, usize)> {
    for k in 0..3 {
        let a = tri[k];
        let b = tri[(k + 1) % 3];
        if (a == u && b == v) || (a == v && b == u) {
            return Some((k, (k + 1) % 3, (k + 2) % 3));
        }
    }
    None
}

/// Find exact directed edge `a -> b` in `tri`, returning `(ka, kb, kc)`.
#[inline]
pub(crate) fn find_exact_directed_edge(
    tri: [usize; 3],
    a: usize,
    b: usize,
) -> Option<(usize, usize, usize)> {
    for k in 0..3 {
        if tri[k] == a && tri[(k + 1) % 3] == b {
            return Some((k, (k + 1) % 3, (k + 2) % 3));
        }
    }
    None
}

/// Bounded-depth alternating-path and alternating-cycle weight optimizer on the degree-<=3 dual graph.
pub(crate) fn optimize_matching(
    adj: &[[(usize, usize); 3]],
    deg: &[u8],
    cands: &[CandidateEdge],
    partner: &mut [usize],
    partner_edge: &mut [usize],
) {
    let n = partner.len();
    // Bounded alternating search depth (up to 9 edges -> 10 vertices).
    const MAX_STEPS: usize = 5; // up to 5 added edges (path length 9)
    const MAX_PASSES: usize = 6;
    const EPS: f64 = 1e-7;

    for _pass in 0..MAX_PASSES {
        let mut improved = false;

        // 1. Alternating paths starting from every unmatched triangle:
        //    - Odd-length path ending at another unmatched triangle: +1 cardinality!
        //    - Even-length path shifting an unmatched slot: strictly higher total weight!
        for start in 0..n {
            if partner[start] != NONE || deg[start] == 0 {
                continue;
            }
            let mut best_delta = EPS;
            let mut best_len = 0usize;
            let mut best_verts = [NONE; MAX_STEPS * 2 + 1];
            let mut best_edges = [NONE; MAX_STEPS];

            let mut cur_verts = [NONE; MAX_STEPS * 2 + 1];
            let mut cur_edges = [NONE; MAX_STEPS];
            cur_verts[0] = start;

            #[allow(clippy::too_many_arguments)]
            fn dfs_alt(
                u: usize,
                step: usize,
                delta: f64,
                adj: &[[(usize, usize); 3]],
                deg: &[u8],
                cands: &[CandidateEdge],
                partner: &[usize],
                partner_edge: &[usize],
                cur_verts: &mut [usize; MAX_STEPS * 2 + 1],
                cur_edges: &mut [usize; MAX_STEPS],
                best_delta: &mut f64,
                best_len: &mut usize,
                best_verts: &mut [usize; MAX_STEPS * 2 + 1],
                best_edges: &mut [usize; MAX_STEPS],
            ) {
                let v_len = step * 2 + 1;
                for k in 0..deg[u] as usize {
                    let (v, ei) = adj[u][k];
                    if partner[u] == v {
                        continue;
                    }
                    // Ensure simple path (all vertices distinct)
                    if cur_verts[..v_len].contains(&v) {
                        continue;
                    }
                    let add_w = cands[ei].weight;
                    cur_edges[step] = ei;
                    cur_verts[v_len] = v;

                    let pv = partner[v];
                    if pv == NONE {
                        // Augmenting path! Cardinality +1.
                        let cand_delta = delta + add_w;
                        if cand_delta > *best_delta {
                            *best_delta = cand_delta;
                            *best_len = step + 1;
                            best_verts[..=v_len].copy_from_slice(&cur_verts[..=v_len]);
                            best_edges[..=step].copy_from_slice(&cur_edges[..=step]);
                        }
                    } else if !cur_verts[..=v_len].contains(&pv) {
                        let sub_w = cands[partner_edge[v]].weight;
                        let next_delta = delta + add_w - sub_w;
                        cur_verts[v_len + 1] = pv;

                        // Even-length weight-improving shift (leaves `pv` unmatched instead of `start`).
                        if next_delta > *best_delta {
                            *best_delta = next_delta;
                            *best_len = step + 1;
                            best_verts[..=(v_len + 1)].copy_from_slice(&cur_verts[..=(v_len + 1)]);
                            best_edges[..=step].copy_from_slice(&cur_edges[..=step]);
                        }
                        if step + 1 < MAX_STEPS {
                            dfs_alt(
                                pv,
                                step + 1,
                                next_delta,
                                adj,
                                deg,
                                cands,
                                partner,
                                partner_edge,
                                cur_verts,
                                cur_edges,
                                best_delta,
                                best_len,
                                best_verts,
                                best_edges,
                            );
                        }
                    }
                }
            }

            dfs_alt(
                start,
                0,
                0.0,
                adj,
                deg,
                cands,
                partner,
                partner_edge,
                &mut cur_verts,
                &mut cur_edges,
                &mut best_delta,
                &mut best_len,
                &mut best_verts,
                &mut best_edges,
            );

            if best_len > 0 {
                // Check whether the winning path ended at an unmatched vertex or a matched vertex `pv`.
                let last_added_v = best_verts[best_len * 2 - 1];
                let tail_pv = partner[last_added_v];
                if tail_pv != NONE {
                    partner[tail_pv] = NONE;
                    partner_edge[tail_pv] = NONE;
                }
                for s in 0..best_len {
                    let a = best_verts[s * 2];
                    let b = best_verts[s * 2 + 1];
                    match_pair(a, b, best_edges[s], partner, partner_edge);
                }
                improved = true;
            }
        }

        // 2. Alternating 4-cycle flips (`a == b`, `c == d` -> `a == c`, `b == d`) for grid/strip quality.
        for a in 0..n {
            let b = partner[a];
            if b == NONE || a > b {
                continue;
            }
            let w_ab = cands[partner_edge[a]].weight;
            let mut flipped = false;
            for ka in 0..deg[a] as usize {
                let (c, e_ac) = adj[a][ka];
                if c == b {
                    continue;
                }
                let d = partner[c];
                if d == NONE || d == a || d == b {
                    continue;
                }
                // Check if edge (b, d) exists
                for kb in 0..deg[b] as usize {
                    let (nb, e_bd) = adj[b][kb];
                    if nb == d {
                        let w_cd = cands[partner_edge[c]].weight;
                        let gain = (cands[e_ac].weight + cands[e_bd].weight) - (w_ab + w_cd);
                        if gain > EPS {
                            match_pair(a, c, e_ac, partner, partner_edge);
                            match_pair(b, d, e_bd, partner, partner_edge);
                            improved = true;
                            flipped = true;
                        }
                        break;
                    }
                }
                if flipped {
                    break;
                }
            }
        }

        if !improved {
            break;
        }
    }
}

/// Count non-manifold edges (undirected edges shared by > 2 faces) on the resulting mixed quad/tri mesh.
pub(crate) fn count_polygon_non_manifold(
    quads: &[QuadFace],
    residual_tris: &[usize],
    tris: &[[usize; 3]],
) -> usize {
    let mut edges: Vec<u64> = Vec::with_capacity(quads.len() * 4 + residual_tris.len() * 3);
    let mut push_edge = |u: usize, v: usize| {
        let (lo, hi) = if u < v {
            (u as u64, v as u64)
        } else {
            (v as u64, u as u64)
        };
        edges.push((lo << 32) | hi);
    };
    for q in quads {
        for k in 0..4 {
            push_edge(q.verts[k], q.verts[(k + 1) & 3]);
        }
    }
    for &ti in residual_tris {
        let t = tris[ti];
        for k in 0..3 {
            push_edge(t[k], t[(k + 1) % 3]);
        }
    }
    edges.sort_unstable();
    let mut nm = 0usize;
    let mut i = 0usize;
    while i < edges.len() {
        let k = edges[i];
        let mut j = i + 1;
        while j < edges.len() && edges[j] == k {
            j += 1;
        }
        if j - i > 2 {
            nm += 1;
        }
        i = j;
    }
    nm
}
