//! Quadrify entry points and pairing phase (field-aligned retopo orchestration).
use crate::bvh::TriBvh;
use crate::math::Vec3;
use crate::mesh::Mesh;
use std::collections::BTreeSet;

use super::field::compute_cross_field;
use super::matching::{
    count_polygon_non_manifold, evaluate_candidate, find_exact_directed_edge, first_edge_weight,
    match_pair, optimize_matching,
};
use super::retopo::{retopo_align_triangles, subdivide_to_all_quads};
use super::types::{CandidateEdge, QuadFace, QuadOptions, QuadReport, uv_dist_sq, NONE};

/// Pair adjacent manifold triangles into a clean quad-dominant polygonal representation while
/// leaving `mesh.tris` untouched for downstream triangle-only engines (glTF, physics, BVH, baking).
pub fn quadrify_mesh(mesh: &Mesh, opts: QuadOptions) -> QuadReport {
    quadrify_mesh_with_field(mesh, opts, None, None)
}

/// [`quadrify_mesh`] with landmark constraint edges never merged across
/// (kernel parity §6; edges from `super::landmarks::landmark_constraint_edges`).
pub(crate) fn quadrify_mesh_constrained(
    mesh: &Mesh,
    opts: QuadOptions,
    constraints: &BTreeSet<(usize, usize)>,
) -> QuadReport {
    quadrify_mesh_with_field(mesh, opts, None, Some(constraints))
}

/// Field-aligned quad retopology (`retopo=true` and/or `all_quads=true`): computes a crease-locked
/// 4-RoSy principal-curvature cross-field, aligns interior edges via fold-guarded flips +
/// BVH-projected tangential relaxation, scores quad pairing against the cross-field, and optionally
/// splits residual triangles into a `100%` all-quad manifold mesh.
pub fn quadrify_retopo(mesh: &mut Mesh, opts: QuadOptions) -> QuadReport {
    quadrify_retopo_impl(mesh, opts, None)
}

/// [`quadrify_retopo`] with landmark constraint edges preserved through both
/// the flip phase and the pairing phase (kernel parity §6).
pub(crate) fn quadrify_retopo_constrained(
    mesh: &mut Mesh,
    opts: QuadOptions,
    constraints: &BTreeSet<(usize, usize)>,
) -> QuadReport {
    quadrify_retopo_impl(mesh, opts, Some(constraints))
}

fn quadrify_retopo_impl(
    mesh: &mut Mesh,
    opts: QuadOptions,
    constraints: Option<&BTreeSet<(usize, usize)>>,
) -> QuadReport {
    if !opts.retopo && !opts.all_quads {
        return match constraints {
            Some(c) => quadrify_mesh_constrained(mesh, opts, c),
            None => quadrify_mesh(mesh, opts),
        };
    }
    if mesh.tris.len() < 2 {
        return match constraints {
            Some(c) => quadrify_mesh_constrained(mesh, opts, c),
            None => quadrify_mesh(mesh, opts),
        };
    }
    let ref_bvh = TriBvh::build(mesh);
    let field = if opts.retopo {
        let cf = compute_cross_field(mesh, opts.max_angle_deg, opts.preserve_uvs);
        retopo_align_triangles(mesh, &ref_bvh, &cf, opts.max_angle_deg, opts.preserve_uvs, constraints);
        Some(compute_cross_field(
            mesh,
            opts.max_angle_deg,
            opts.preserve_uvs,
        ))
    } else {
        None
    };

    let qr = quadrify_mesh_with_field(mesh, opts, field.as_deref(), constraints);
    if opts.all_quads && (!qr.quads.is_empty() || !qr.residual_tris.is_empty()) {
        subdivide_to_all_quads(mesh, &ref_bvh, &qr)
    } else {
        qr
    }
}

fn quadrify_mesh_with_field(
    mesh: &Mesh,
    opts: QuadOptions,
    cross_field: Option<&[(Vec3, Vec3)]>,
    constraints: Option<&BTreeSet<(usize, usize)>>,
) -> QuadReport {
    let f_cnt = mesh.tris.len();
    if f_cnt < 2 {
        return QuadReport {
            quads: Vec::new(),
            residual_tris: (0..f_cnt).collect(),
            source_tris: f_cnt,
            quad_tri_ratio: 0.0,
            quad_face_ratio: 0.0,
            mean_angle_dev_deg: 0.0,
            angle_outliers_pct: 0.0,
            mean_dihedral_deg: 0.0,
            non_manifold_edges: 0,
        };
    }

    let max_angle_deg = opts.max_angle_deg.clamp(0.1, 89.0);
    let min_corner_deg = opts.min_corner_deg.clamp(1.0, 89.0);
    let max_corner_deg = opts.max_corner_deg.clamp(91.0, 179.0);
    let has_uvs = opts.preserve_uvs && mesh.has_uvs();
    let has_mats = mesh.has_materials();
    let has_parts = mesh.has_parts();

    // Step 1: Flat-sort half-edges to find all manifold interior edges with zero HashMap overhead.
    let mut half_edges: Vec<(u64, u32)> = Vec::with_capacity(f_cnt * 3);
    for (ti, &t) in mesh.tris.iter().enumerate() {
        let ti32 = ti as u32;
        for (u, v) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
            if u == v {
                continue;
            }
            let (lo, hi, fwd) = if u < v {
                (u as u64, v as u64, 0u32)
            } else {
                (v as u64, u as u64, 1u32 << 31)
            };
            half_edges.push(((lo << 32) | hi, ti32 | fwd));
        }
    }
    half_edges.sort_unstable_by_key(|&(k, _)| k);

    // Step 2: Score every geometrically valid candidate triangle pair.
    let mut candidates: Vec<CandidateEdge> = Vec::new();
    let mut i = 0usize;
    while i < half_edges.len() {
        let key = half_edges[i].0;
        let mut j = i + 1;
        while j < half_edges.len() && half_edges[j].0 == key {
            j += 1;
        }
        if j - i == 2 {
            let d0 = half_edges[i].1;
            let d1 = half_edges[i + 1].1;
            let fwd0 = d0 >> 31;
            let fwd1 = d1 >> 31;
            // Require consistent opposite winding across the shared interior edge.
            if fwd0 != fwd1 {
                let t0 = (d0 & 0x7FFF_FFFF) as usize;
                let t1 = (d1 & 0x7FFF_FFFF) as usize;
                let u = (key >> 32) as usize;
                let v = (key & 0xFFFF_FFFF) as usize;
                // Landmark constraint edges are hard quad boundaries: never
                // pair triangles across them (kernel parity §6). Expressed
                // as a condition conjunct — a `continue` here would skip the
                // `i = j` advance below and loop forever.
                if t0 != t1
                    && (!has_mats || mesh.tri_mat[t0] == mesh.tri_mat[t1])
                    && (!has_parts || mesh.tri_part[t0] == mesh.tri_part[t1])
                    && !constraints.is_some_and(|c| c.contains(&(u, v)))
                {
                    if let Some(cand) = evaluate_candidate(
                        mesh,
                        t0,
                        t1,
                        u,
                        v,
                        max_angle_deg,
                        min_corner_deg,
                        max_corner_deg,
                        has_uvs,
                        has_mats,
                        has_parts,
                        cross_field,
                    ) {
                        candidates.push(cand);
                    }
                }
            }
        }
        i = j;
    }

    if candidates.is_empty() {
        let nm = count_polygon_non_manifold(&[], &(0..f_cnt).collect::<Vec<_>>(), &mesh.tris);
        return QuadReport {
            quads: Vec::new(),
            residual_tris: (0..f_cnt).collect(),
            source_tris: f_cnt,
            quad_tri_ratio: 0.0,
            quad_face_ratio: 0.0,
            mean_angle_dev_deg: 0.0,
            angle_outliers_pct: 0.0,
            mean_dihedral_deg: 0.0,
            non_manifold_edges: nm,
        };
    }

    // Step 3: Build compact fixed-capacity dual graph (every triangle has degree <= 3!).
    let mut adj: Vec<[(usize, usize); 3]> = vec![[(NONE, NONE); 3]; f_cnt];
    let mut deg: Vec<u8> = vec![0; f_cnt];
    for (ei, c) in candidates.iter().enumerate() {
        let d0 = deg[c.t0] as usize;
        let d1 = deg[c.t1] as usize;
        if d0 < 3 && d1 < 3 {
            adj[c.t0][d0] = (c.t1, ei);
            deg[c.t0] += 1;
            adj[c.t1][d1] = (c.t0, ei);
            deg[c.t1] += 1;
        }
    }

    // Step 4: Leaf-priority + descending-weight greedy initialization.
    let mut partner: Vec<usize> = vec![NONE; f_cnt];
    let mut partner_edge: Vec<usize> = vec![NONE; f_cnt];

    // 4a. Iteratively match degree-1 leaf triangles (preserves maximum cardinality on trees/strips).
    let mut active_deg: Vec<u8> = deg.clone();
    let mut leaf_queue: Vec<usize> = (0..f_cnt).filter(|&t| active_deg[t] == 1).collect();
    // Sort initial leaves by their unique incident edge weight descending for tie quality.
    leaf_queue.sort_by(|&a, &b| {
        let wa = first_edge_weight(a, &adj, &deg, &candidates);
        let wb = first_edge_weight(b, &adj, &deg, &candidates);
        wb.partial_cmp(&wa).unwrap_or(std::cmp::Ordering::Equal)
    });

    let mut q_head = 0usize;
    while q_head < leaf_queue.len() {
        let u = leaf_queue[q_head];
        q_head += 1;
        if partner[u] != NONE || active_deg[u] != 1 {
            continue;
        }
        // Find the single unmatched neighbor of u.
        let mut best_v = NONE;
        let mut best_ei = NONE;
        for k in 0..deg[u] as usize {
            let (v, ei) = adj[u][k];
            if partner[v] == NONE {
                best_v = v;
                best_ei = ei;
                break;
            }
        }
        if best_v == NONE {
            continue;
        }
        // If `best_v` also connects to another unmatched leaf with strictly better weight, prefer that leaf.
        let mut chosen_u = u;
        let mut chosen_ei = best_ei;
        let mut chosen_w = candidates[best_ei].weight;
        for k in 0..deg[best_v] as usize {
            let (w, ei) = adj[best_v][k];
            if w != u
                && partner[w] == NONE
                && active_deg[w] == 1
                && candidates[ei].weight > chosen_w
            {
                chosen_u = w;
                chosen_ei = ei;
                chosen_w = candidates[ei].weight;
            }
        }
        match_pair(chosen_u, best_v, chosen_ei, &mut partner, &mut partner_edge);
        // Decrement active degrees of neighbors of both newly matched vertices.
        for &matched in &[chosen_u, best_v] {
            for k in 0..deg[matched] as usize {
                let nb = adj[matched][k].0;
                if partner[nb] == NONE && active_deg[nb] > 0 {
                    active_deg[nb] -= 1;
                    if active_deg[nb] == 1 {
                        leaf_queue.push(nb);
                    }
                }
            }
        }
    }

    // 4b. Greedy descending-weight pass on all remaining unmatched edges.
    let mut order: Vec<usize> = (0..candidates.len()).collect();
    order.sort_by(|&a, &b| {
        candidates[b]
            .weight
            .partial_cmp(&candidates[a].weight)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.cmp(&b))
    });
    for &ei in &order {
        let c = &candidates[ei];
        if partner[c.t0] == NONE && partner[c.t1] == NONE {
            match_pair(c.t0, c.t1, ei, &mut partner, &mut partner_edge);
        }
    }

    // Step 5: Global alternating-path & alternating-cycle maximum-weight optimization.
    // Every triangle has degree <= 3, so alternating paths branch by at most 2 per step and
    // bounded-depth search runs in microseconds/milliseconds while improving both cardinality & quality.
    optimize_matching(&adj, &deg, &candidates, &mut partner, &mut partner_edge);

    // Step 6: Assemble deterministic `QuadReport` and exact quality metrics.
    let mut quads: Vec<QuadFace> = Vec::with_capacity(f_cnt / 2);
    let mut residual_tris: Vec<usize> = Vec::new();
    let mut angle_dev_sum = 0.0_f64;
    let mut angle_outliers = 0usize;
    let mut dihedral_sum = 0.0_f64;

    for t in 0..f_cnt {
        let p = partner[t];
        if p == NONE {
            residual_tris.push(t);
        } else if t < p {
            let ei = partner_edge[t];
            let cand = &candidates[ei];
            quads.push(cand.quad.clone());
            dihedral_sum += cand.dihedral_deg;
            for &ang in &cand.corner_angles_deg {
                angle_dev_sum += (ang - 90.0).abs();
                if ang < 30.0 || ang > 150.0 {
                    angle_outliers += 1;
                }
            }
        }
    }

    let q_cnt = quads.len();
    let total_faces = q_cnt + residual_tris.len();
    let quad_tri_ratio = if f_cnt > 0 {
        (2 * q_cnt) as f64 / f_cnt as f64
    } else {
        0.0
    };
    let quad_face_ratio = if total_faces > 0 {
        q_cnt as f64 / total_faces as f64
    } else {
        0.0
    };
    let mean_angle_dev_deg = if q_cnt > 0 {
        angle_dev_sum / (4 * q_cnt) as f64
    } else {
        0.0
    };
    let angle_outliers_pct = if q_cnt > 0 {
        100.0 * angle_outliers as f64 / (4 * q_cnt) as f64
    } else {
        0.0
    };
    let mean_dihedral_deg = if q_cnt > 0 {
        dihedral_sum / q_cnt as f64
    } else {
        0.0
    };
    let non_manifold_edges = count_polygon_non_manifold(&quads, &residual_tris, &mesh.tris);

    QuadReport {
        quads,
        residual_tris,
        source_tris: f_cnt,
        quad_tri_ratio,
        quad_face_ratio,
        mean_angle_dev_deg,
        angle_outliers_pct,
        mean_dihedral_deg,
        non_manifold_edges,
    }
}

/// Check if a quad's stored source UV corners remain continuous across the merged diagonal on `mesh`.
/// (Guards against torn UVs if `uv_pack()` was executed *after* `quadrify()`.)
pub fn quad_uvs_continuous(mesh: &Mesh, q: &QuadFace) -> bool {
    if !mesh.has_uvs() {
        return true;
    }
    let [t0, t1] = q.src_tris;
    if t0 >= mesh.tris.len() || t1 >= mesh.tris.len() {
        return false;
    }
    let [a, _d, b, _c] = q.verts;
    let tri0 = mesh.tris[t0];
    let tri1 = mesh.tris[t1];
    let Some((ka0, kb0, _)) = find_exact_directed_edge(tri0, a, b) else {
        return false;
    };
    let Some((kb1, ka1, _)) = find_exact_directed_edge(tri1, b, a) else {
        return false;
    };
    uv_dist_sq(mesh.uvs[t0][ka0], mesh.uvs[t1][ka1]) <= 1e-8
        && uv_dist_sq(mesh.uvs[t0][kb0], mesh.uvs[t1][kb1]) <= 1e-8
}
