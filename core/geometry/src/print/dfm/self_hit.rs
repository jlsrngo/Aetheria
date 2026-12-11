//! Opposing-feature and convex-corner/apex self-hit detection.
use super::prelude::*;
use super::*;

pub(crate) struct BoundaryVertexStub {
    pub(crate) vert: usize,
    pub(crate) is_out: bool,
    pub(crate) dir: (f64, f64),
    pub(crate) pos2: (f64, f64),
}

#[expect(
    clippy::too_many_arguments,
    reason = "internal DFM geometry helper passing precomputed mesh adjacency tables"
)]
pub(crate) fn has_opposing_vert_or_ridge_face(
    mesh: &PolyMesh,
    patch_idx: usize,
    patch_normal: Vec3,
    v_idx: usize,
    vert_faces: &[Vec<usize>],
    vert_neighbors: &[Vec<(usize, f64)>],
    face_to_patch: &[usize],
    face_normals: &[Vec3],
    cos_20: f64,
    min_wall: f64,
) -> bool {
    let is_opp_face = |f_opp: usize| -> bool {
        let opp_p = face_to_patch.get(f_opp).copied().unwrap_or(usize::MAX);
        opp_p != usize::MAX
            && opp_p != patch_idx
            && patch_normal.dot(face_normals[f_opp]) <= -cos_20
    };

    if vert_faces
        .get(v_idx)
        .is_some_and(|inc| inc.iter().any(|&f_opp| is_opp_face(f_opp)))
    {
        return true;
    }

    let sin_10 = 10.0f64.to_radians().sin();
    let mut apex_normals = vec![patch_normal];
    if let Some(inc) = vert_faces.get(v_idx) {
        for &f_opp in inc {
            let opp_p = face_to_patch.get(f_opp).copied().unwrap_or(usize::MAX);
            if opp_p != usize::MAX && opp_p != patch_idx {
                let fnrm = face_normals[f_opp];
                if fnrm.is_finite()
                    && fnrm.len_sq() >= 0.5
                    && patch_normal.dot(fnrm) < -0.25
                    && !apex_normals.iter().any(|&n| n.dot(fnrm) > 0.995)
                {
                    apex_normals.push(fnrm);
                }
            }
        }
    }
    if is_acute_3_sided_needle(&apex_normals, sin_10) {
        return true;
    }

    let max_dist = 1.5 * min_wall;
    if max_dist <= 0.0 || !max_dist.is_finite() || v_idx >= mesh.verts.len() {
        return false;
    }

    let v_start = mesh.verts[v_idx];
    let inward = -patch_normal;
    const MAX_VISITED: usize = 64;
    let mut best: Vec<(usize, f64)> = Vec::with_capacity(16);
    best.push((v_idx, 0.0));
    let mut expanded = [false; MAX_VISITED];

    loop {
        let mut pick_idx = None;
        let mut pick_dist = f64::INFINITY;
        for (idx, &(_, d)) in best.iter().enumerate() {
            if !expanded[idx] && d < pick_dist {
                pick_dist = d;
                pick_idx = Some(idx);
            }
        }
        let Some(cur_slot) = pick_idx else {
            break;
        };
        expanded[cur_slot] = true;
        let cur_v = best[cur_slot].0;

        if cur_v != v_idx
            && (mesh.verts[cur_v] - v_start).dot(inward) > 0.0
            && vert_faces
                .get(cur_v)
                .is_some_and(|inc| inc.iter().any(|&f_opp| is_opp_face(f_opp)))
        {
            return true;
        }

        if let Some(nbrs) = vert_neighbors.get(cur_v) {
            for &(nb, edge_len) in nbrs {
                let nd = pick_dist + edge_len;
                if nd > max_dist + 1e-9 {
                    continue;
                }
                if let Some(existing) = best.iter_mut().find(|(v, _)| *v == nb) {
                    if nd < existing.1 {
                        existing.1 = nd;
                    }
                } else if best.len() < MAX_VISITED {
                    best.push((nb, nd));
                }
            }
        }
    }

    false
}

#[expect(
    clippy::too_many_arguments,
    reason = "internal DFM geometry helper passing precomputed mesh adjacency tables"
)]
pub(crate) fn collect_patch_vertex_tip_samples(
    mesh: &PolyMesh,
    patch_idx: usize,
    patch: &PlanarPatch,
    patch_tris: &[PatchTri],
    vert_faces: &[Vec<usize>],
    vert_neighbors: &[Vec<(usize, f64)>],
    face_to_patch: &[usize],
    face_normals: &[Vec3],
    cos_20: f64,
    min_wall: f64,
    max_added: usize,
    out: &mut Vec<(Vec3, usize)>,
) {
    if patch.boundary_edges.is_empty() || max_added == 0 {
        return;
    }
    let mut stubs: Vec<BoundaryVertexStub> = Vec::with_capacity(patch.boundary_edges.len() * 2);
    for be in &patch.boundary_edges {
        let ex = be.b2.0 - be.a2.0;
        let ey = be.b2.1 - be.a2.1;
        let elen = ex.hypot(ey);
        if elen < 1e-9 {
            continue;
        }
        let dir = (ex / elen, ey / elen);
        stubs.push(BoundaryVertexStub {
            vert: be.u,
            is_out: true,
            dir,
            pos2: be.a2,
        });
        stubs.push(BoundaryVertexStub {
            vert: be.v,
            is_out: false,
            dir: (-dir.0, -dir.1),
            pos2: be.b2,
        });
    }
    stubs.sort_unstable_by_key(|s| s.vert);

    let mut added = 0usize;
    let mut i = 0usize;
    while i < stubs.len() && added < max_added {
        let v_idx = stubs[i].vert;
        let mut j = i + 1;
        while j < stubs.len() && stubs[j].vert == v_idx {
            j += 1;
        }
        if j - i == 2 && stubs[i].is_out != stubs[i + 1].is_out {
            let (d_out, v2) = if stubs[i].is_out {
                (stubs[i].dir, stubs[i].pos2)
            } else {
                (stubs[i + 1].dir, stubs[i + 1].pos2)
            };
            let d_in = if stubs[i].is_out {
                stubs[i + 1].dir
            } else {
                stubs[i].dir
            };
            let cross = d_out.0 * d_in.1 - d_out.1 * d_in.0;
            let dot = d_out.0 * d_in.0 + d_out.1 * d_in.1;
            if cross > 1e-6 {
                let has_opposing_vert_face = dot <= 0.5
                    && has_opposing_vert_or_ridge_face(
                        mesh,
                        patch_idx,
                        patch.normal,
                        v_idx,
                        vert_faces,
                        vert_neighbors,
                        face_to_patch,
                        face_normals,
                        cos_20,
                        min_wall,
                    );
                if dot > 0.5 || has_opposing_vert_face {
                    let bx = d_out.0 + d_in.0;
                    let by = d_out.1 + d_in.1;
                    let blen = bx.hypot(by);
                    if blen > 1e-6 {
                        let bisector = (bx / blen, by / blen);
                        for probe_d in [0.15 * min_wall, 0.5 * min_wall] {
                            let q = (v2.0 + bisector.0 * probe_d, v2.1 + bisector.1 * probe_d);
                            if let Some((pt3, owner_fi)) = find_pt_in_patch_tris(q, patch_tris) {
                                let before = out.len();
                                push_unique_sample(out, pt3, owner_fi);
                                if out.len() > before {
                                    added += 1;
                                }
                                break;
                            }
                        }
                    }
                }
            }
        }
        i = j;
    }
}

pub(crate) fn patch_extent_from_point(
    mesh: &PolyMesh,
    patches: &[PlanarPatch],
    start_patch_idx: usize,
    apex: Vec3,
    min_wall: f64,
) -> f64 {
    let start_n = patches[start_patch_idx].normal;
    let bfs_radius = 4.0 * min_wall;
    let mut visited = BTreeSet::new();
    let mut queue = std::collections::VecDeque::new();
    visited.insert(start_patch_idx);
    queue.push_back(start_patch_idx);
    let mut max_d = 0.0f64;

    while let Some(pid) = queue.pop_front() {
        let p = &patches[pid];
        for be in &p.boundary_edges {
            let va = mesh.verts[be.u];
            let vb = mesh.verts[be.v];
            max_d = max_d.max((va - apex).len()).max((vb - apex).len());
            if max_d >= 2.0 * min_wall {
                return max_d;
            }
            if let Some(ap) = be.adj_patch {
                if !visited.contains(&ap)
                    && start_n.dot(patches[ap].normal) >= 0.866
                    && dist_pt_seg_3d(apex, va, vb) <= bfs_radius
                    && visited.len() < 64
                {
                    visited.insert(ap);
                    queue.push_back(ap);
                }
            }
        }
    }
    max_d
}

pub(crate) fn is_convex_apex_self_hit(
    mesh: &PolyMesh,
    patches: &[PlanarPatch],
    face_to_patch: &[usize],
    patch_idx: usize,
    origin: Vec3,
    hit: &crate::print::bvh::RayHit,
    min_wall: f64,
) -> bool {
    let Some(&hit_patch_idx) = face_to_patch.get(hit.face_idx) else {
        return false;
    };
    if hit_patch_idx == usize::MAX || hit_patch_idx == patch_idx {
        return false;
    }
    let patch = &patches[patch_idx];
    let hit_patch = &patches[hit_patch_idx];
    let delta = hit.point - origin;
    if delta.dot(patch.normal) >= -1e-6 || delta.dot(hit.normal) <= 1e-6 {
        return false;
    }

    let max_apex_dist = 3.0 * min_wall;
    let min_span = 2.0 * min_wall;

    // If patch and hit_patch share a boundary edge near the hit, is_convex_corner_self_hit
    // already evaluated whether both flanks meet the >= 2 * min_wall inward span requirement.
    if patch.boundary_edges.iter().any(|be| {
        be.adj_patch == Some(hit_patch_idx)
            && dist_pt_seg_3d(origin, mesh.verts[be.u], mesh.verts[be.v]) <= max_apex_dist
            && dist_pt_seg_3d(hit.point, mesh.verts[be.u], mesh.verts[be.v]) <= max_apex_dist
    }) {
        return false;
    }

    for be in &patch.boundary_edges {
        let v_idx = be.u;
        let v_pos = mesh.verts[v_idx];
        if (origin - v_pos).len() > max_apex_dist || (hit.point - v_pos).len() > max_apex_dist {
            continue;
        }
        let shared = hit_patch
            .boundary_edges
            .iter()
            .any(|hbe| hbe.u == v_idx || (mesh.verts[hbe.u] - v_pos).len_sq() < 1e-8);
        if !shared {
            continue;
        }
        if patch_extent_from_point(mesh, patches, patch_idx, v_pos, min_wall) >= min_span
            && patch_extent_from_point(mesh, patches, hit_patch_idx, v_pos, min_wall) >= min_span
        {
            return true;
        }
    }

    false
}
