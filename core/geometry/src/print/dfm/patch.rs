//! Planar patch segmentation and thin-wall/razor/needle probes.
use super::prelude::*;
use super::*;

pub(crate) struct PatchBoundaryEdge {
    pub(crate) u: usize,
    pub(crate) v: usize,
    pub(crate) a2: (f64, f64),
    pub(crate) b2: (f64, f64),
    pub(crate) adj_face: Option<usize>,
    pub(crate) adj_patch: Option<usize>,
}

pub(crate) struct PlanarPatch {
    pub(crate) faces: Vec<usize>,
    pub(crate) normal: Vec3,
    pub(crate) u_axis: Vec3,
    pub(crate) v_axis: Vec3,
    pub(crate) origin: Vec3,
    pub(crate) area: f64,
    pub(crate) u_min: f64,
    pub(crate) u_max: f64,
    pub(crate) v_min: f64,
    pub(crate) v_max: f64,
    pub(crate) boundary_edges: Vec<PatchBoundaryEdge>,
}

pub(crate) struct PatchTri {
    pub(crate) face_idx: usize,
    pub(crate) va: Vec3,
    pub(crate) vb: Vec3,
    pub(crate) vc: Vec3,
    pub(crate) a2: (f64, f64),
    pub(crate) b2: (f64, f64),
    pub(crate) c2: (f64, f64),
    pub(crate) area2: f64,
}

#[inline]
pub(crate) fn is_clean_manifold_edge(adj: &EdgeAdjacency, u: usize, v: usize) -> bool {
    let ek = edge_key(u, v);
    adj.edge_faces.get(&ek).is_some_and(|inc| inc.len() == 2)
        && adj.directed_counts.get(&(u, v)).copied().unwrap_or(0) == 1
        && adj.directed_counts.get(&(v, u)).copied().unwrap_or(0) == 1
}

#[inline]
pub(crate) fn push_unique_sample(out: &mut Vec<(Vec3, usize)>, pt: Vec3, owner_fi: usize) {
    if !out.iter().any(|&(p, _)| (p - pt).len_sq() <= 1e-12) {
        out.push((pt, owner_fi));
    }
}

pub(crate) fn build_planar_patches(
    mesh: &PolyMesh,
    adj: &EdgeAdjacency,
    face_normals: &[Vec3],
    face_areas: &[f64],
) -> (Vec<PlanarPatch>, Vec<usize>) {
    let n_faces = mesh.faces.len();
    let mut face_to_patch = vec![usize::MAX; n_faces];
    let mut patches: Vec<PlanarPatch> = Vec::new();
    let mut stack = Vec::new();

    for seed in 0..n_faces {
        if face_to_patch[seed] != usize::MAX {
            continue;
        }
        let n0 = face_normals[seed];
        let fv0 = &mesh.faces[seed].verts;
        if face_areas[seed] < 1e-6
            || !n0.is_finite()
            || n0.len_sq() < 0.5
            || fv0.len() < 3
            || fv0.iter().any(|&vi| vi >= mesh.verts.len())
        {
            continue;
        }

        let p0 = mesh.verts[fv0[0]];
        let pid = patches.len();
        face_to_patch[seed] = pid;
        stack.clear();
        stack.push(seed);
        let mut patch_faces = Vec::new();

        while let Some(fi) = stack.pop() {
            patch_faces.push(fi);
            let fv = &mesh.faces[fi].verts;
            for i in 0..fv.len() {
                let u = fv[i];
                let v = fv[(i + 1) % fv.len()];
                if !is_clean_manifold_edge(adj, u, v) {
                    continue;
                }
                let Some(nb) = adj.edge_faces[&edge_key(u, v)]
                    .iter()
                    .copied()
                    .find(|&f| f != fi)
                else {
                    continue;
                };
                if face_to_patch[nb] != usize::MAX {
                    continue;
                }
                let nf = face_normals[nb];
                if face_areas[nb] < 1e-6 || !nf.is_finite() || nf.len_sq() < 0.5 {
                    continue;
                }
                if n0.dot(nf) < 0.999 {
                    continue;
                }
                let nb_verts = &mesh.faces[nb].verts;
                if nb_verts.len() < 3
                    || nb_verts.iter().any(|&vi| {
                        vi >= mesh.verts.len() || (mesh.verts[vi] - p0).dot(n0).abs() > 1e-3
                    })
                {
                    continue;
                }
                face_to_patch[nb] = pid;
                stack.push(nb);
            }
        }

        patch_faces.sort_unstable();
        let (u_axis, v_axis) = ortho_basis(n0);
        let proj2 = |p: Vec3| -> (f64, f64) {
            let d = p - p0;
            (d.dot(u_axis), d.dot(v_axis))
        };

        let mut area = 0.0;
        let mut u_min = f64::INFINITY;
        let mut u_max = f64::NEG_INFINITY;
        let mut v_min = f64::INFINITY;
        let mut v_max = f64::NEG_INFINITY;
        let mut boundary_edges = Vec::new();

        for &fi in &patch_faces {
            area += face_areas[fi];
            let fv = &mesh.faces[fi].verts;
            for i in 0..fv.len() {
                let u = fv[i];
                let v = fv[(i + 1) % fv.len()];
                let q = proj2(mesh.verts[u]);
                u_min = u_min.min(q.0);
                u_max = u_max.max(q.0);
                v_min = v_min.min(q.1);
                v_max = v_max.max(q.1);

                if is_clean_manifold_edge(adj, u, v) {
                    let nb = adj.edge_faces[&edge_key(u, v)]
                        .iter()
                        .copied()
                        .find(|&f| f != fi);
                    if nb.is_some_and(|n| face_to_patch[n] == pid) {
                        continue;
                    }
                    boundary_edges.push(PatchBoundaryEdge {
                        u,
                        v,
                        a2: q,
                        b2: proj2(mesh.verts[v]),
                        adj_face: nb,
                        adj_patch: None,
                    });
                } else {
                    boundary_edges.push(PatchBoundaryEdge {
                        u,
                        v,
                        a2: q,
                        b2: proj2(mesh.verts[v]),
                        adj_face: None,
                        adj_patch: None,
                    });
                }
            }
        }

        patches.push(PlanarPatch {
            faces: patch_faces,
            normal: n0,
            u_axis,
            v_axis,
            origin: p0,
            area,
            u_min,
            u_max,
            v_min,
            v_max,
            boundary_edges,
        });
    }

    for patch in &mut patches {
        for be in &mut patch.boundary_edges {
            if let Some(af) = be.adj_face {
                let ap = face_to_patch[af];
                if ap != usize::MAX {
                    be.adj_patch = Some(ap);
                }
            }
        }
    }

    (patches, face_to_patch)
}

pub(crate) fn collect_patch_triangles(mesh: &PolyMesh, patch: &PlanarPatch) -> Vec<PatchTri> {
    let mut tris = Vec::with_capacity(patch.faces.len());
    let proj2 = |p: Vec3| -> (f64, f64) {
        let d = p - patch.origin;
        (d.dot(patch.u_axis), d.dot(patch.v_axis))
    };
    for &fi in &patch.faces {
        for [ia, ib, ic] in mesh.triangulate_face(fi) {
            if ia >= mesh.verts.len() || ib >= mesh.verts.len() || ic >= mesh.verts.len() {
                continue;
            }
            let va = mesh.verts[ia];
            let vb = mesh.verts[ib];
            let vc = mesh.verts[ic];
            let a2 = proj2(va);
            let b2 = proj2(vb);
            let c2 = proj2(vc);
            let area2 = ((b2.0 - a2.0) * (c2.1 - a2.1) - (b2.1 - a2.1) * (c2.0 - a2.0)).abs();
            if area2 < 1e-12 {
                continue;
            }
            tris.push(PatchTri {
                face_idx: fi,
                va,
                vb,
                vc,
                a2,
                b2,
                c2,
                area2,
            });
        }
    }
    tris
}

pub(crate) fn find_pt_in_patch_tris(q: (f64, f64), tris: &[PatchTri]) -> Option<(Vec3, usize)> {
    for tri in tris {
        let denom = (tri.b2.1 - tri.c2.1) * (tri.a2.0 - tri.c2.0)
            + (tri.c2.0 - tri.b2.0) * (tri.a2.1 - tri.c2.1);
        if denom.abs() < 1e-12 {
            continue;
        }
        let l0 = ((tri.b2.1 - tri.c2.1) * (q.0 - tri.c2.0)
            + (tri.c2.0 - tri.b2.0) * (q.1 - tri.c2.1))
            / denom;
        let l1 = ((tri.c2.1 - tri.a2.1) * (q.0 - tri.c2.0)
            + (tri.a2.0 - tri.c2.0) * (q.1 - tri.c2.1))
            / denom;
        let l2 = 1.0 - l0 - l1;
        if l0 >= -1e-9 && l1 >= -1e-9 && l2 >= -1e-9 {
            return Some((tri.va * l0 + tri.vb * l1 + tri.vc * l2, tri.face_idx));
        }
    }
    None
}

pub(crate) fn min_dist_to_patch_boundary_2d(
    q: (f64, f64),
    boundary_edges: &[PatchBoundaryEdge],
) -> f64 {
    let mut best = f64::INFINITY;
    for be in boundary_edges {
        let d = dist_pt_seg_2d(q, be.a2, be.b2);
        if d < best {
            best = d;
        }
    }
    best
}

pub(crate) fn nearest_patch_boundary_edge_2d(
    q: (f64, f64),
    boundary_edges: &[PatchBoundaryEdge],
) -> Option<(&PatchBoundaryEdge, f64)> {
    let mut best_d = f64::INFINITY;
    let mut best_be = None;
    for be in boundary_edges {
        let d = dist_pt_seg_2d(q, be.a2, be.b2);
        if d < best_d {
            best_d = d;
            best_be = Some(be);
        }
    }
    best_be.map(|be| (be, best_d))
}

pub(crate) fn collect_patch_interior_samples(
    patch: &PlanarPatch,
    patch_tris: &[PatchTri],
    min_wall: f64,
    max_added: usize,
    out: &mut Vec<(Vec3, usize)>,
) -> usize {
    if max_added == 0 {
        return 0;
    }
    let su = patch.u_max - patch.u_min;
    let sv = patch.v_max - patch.v_min;
    if su < 1e-4 || sv < 1e-4 {
        return 0;
    }

    let ku = if su < 3.0 * min_wall {
        1usize
    } else {
        ((su / (4.0 * min_wall)).ceil() as usize).clamp(2, 5)
    };
    let kv = if sv < 3.0 * min_wall {
        1usize
    } else {
        ((sv / (4.0 * min_wall)).ceil() as usize).clamp(2, 5)
    };

    let edge_margin = 1.05 * min_wall;
    let mut added = 0usize;

    for iu in 1..=ku {
        let qu = patch.u_min + su * (iu as f64 / (ku + 1) as f64);
        for iv in 1..=kv {
            if added >= max_added {
                return added;
            }
            let qv = patch.v_min + sv * (iv as f64 / (kv + 1) as f64);
            let q = (qu, qv);

            if patch
                .boundary_edges
                .iter()
                .any(|be| dist_pt_seg_2d(q, be.a2, be.b2) < edge_margin)
            {
                continue;
            }

            if let Some((pt3, owner_fi)) = find_pt_in_patch_tris(q, patch_tris) {
                let before = out.len();
                push_unique_sample(out, pt3, owner_fi);
                if out.len() > before {
                    added += 1;
                }
            }
        }
    }
    added
}

#[inline]
pub(crate) fn is_convex_boundary_edge(
    mesh: &PolyMesh,
    n_out: Vec3,
    be: &PatchBoundaryEdge,
    adj_normal: Vec3,
) -> bool {
    let e_vec = mesh.verts[be.v] - mesh.verts[be.u];
    let elen = e_vec.len();
    if elen < 1e-9 {
        return false;
    }
    let e_dir = e_vec / elen;
    e_dir.cross(n_out).dot(adj_normal) > 1e-6
}

pub(crate) fn dist_pt_seg_3d(p: Vec3, a: Vec3, b: Vec3) -> f64 {
    let ab = b - a;
    let l2 = ab.len_sq();
    if l2 < 1e-12 {
        return (p - a).len();
    }
    let t = ((p - a).dot(ab) / l2).clamp(0.0, 1.0);
    (p - (a + ab * t)).len()
}

pub(crate) fn ray_seg_2d(
    o: (f64, f64),
    d: (f64, f64),
    a: (f64, f64),
    b: (f64, f64),
) -> Option<f64> {
    let sx = b.0 - a.0;
    let sy = b.1 - a.1;
    let denom = d.0 * sy - d.1 * sx;
    if denom.abs() < 1e-12 {
        return None;
    }
    let qx = a.0 - o.0;
    let qy = a.1 - o.1;
    let t = (qx * sy - qy * sx) / denom;
    let s = (qx * d.1 - qy * d.0) / denom;
    if t > 1e-6 && (-1e-7..=1.0 + 1e-7).contains(&s) {
        Some(t)
    } else {
        None
    }
}

pub(crate) fn local_patch_width_2d(
    patch: &PlanarPatch,
    c2: (f64, f64),
    nearest_be: &PatchBoundaryEdge,
    d_bnd: f64,
) -> f64 {
    let ex = nearest_be.b2.0 - nearest_be.a2.0;
    let ey = nearest_be.b2.1 - nearest_be.a2.1;
    let elen = ex.hypot(ey);
    if elen < 1e-9 {
        return 0.0;
    }
    let tx = ex / elen;
    let ty = ey / elen;
    let inward = (-ty, tx);
    let tang_pos = (tx, ty);
    let tang_neg = (-tx, -ty);

    let mut t_in = f64::INFINITY;
    let mut t_pos = f64::INFINITY;
    let mut t_neg = f64::INFINITY;

    for be in &patch.boundary_edges {
        if let Some(t) = ray_seg_2d(c2, inward, be.a2, be.b2) {
            t_in = t_in.min(t);
        }
        if let Some(t) = ray_seg_2d(c2, tang_pos, be.a2, be.b2) {
            t_pos = t_pos.min(t);
        }
        if let Some(t) = ray_seg_2d(c2, tang_neg, be.a2, be.b2) {
            t_neg = t_neg.min(t);
        }
    }

    let w_normal = if t_in.is_finite() {
        d_bnd + t_in
    } else {
        f64::INFINITY
    };
    let w_along = if t_pos.is_finite() && t_neg.is_finite() {
        t_pos + t_neg
    } else {
        f64::INFINITY
    };
    w_normal.min(w_along)
}

pub(crate) fn patch_inward_span_2d(
    patch: &PlanarPatch,
    p2: (f64, f64),
    be: &PatchBoundaryEdge,
) -> f64 {
    let ex = be.b2.0 - be.a2.0;
    let ey = be.b2.1 - be.a2.1;
    let elen = ex.hypot(ey);
    if elen < 1e-9 {
        return 0.0;
    }
    let inward2 = (-ey / elen, ex / elen);
    let start_ek = edge_key(be.u, be.v);
    let mut best = f64::INFINITY;
    for other in &patch.boundary_edges {
        if edge_key(other.u, other.v) == start_ek {
            continue;
        }
        if let Some(t) = ray_seg_2d(p2, inward2, other.a2, other.b2) {
            best = best.min(t);
        }
    }
    if best.is_finite() {
        best
    } else {
        0.0
    }
}

pub(crate) fn hit_patch_inward_span(
    mesh: &PolyMesh,
    patches: &[PlanarPatch],
    hit_patch_idx: usize,
    be: &PatchBoundaryEdge,
    p_edge: Vec3,
    e_dir: Vec3,
    min_wall: f64,
) -> f64 {
    let hit_patch = &patches[hit_patch_idx];
    let inward_3d = hit_patch.normal.cross(-e_dir);
    let in_len = inward_3d.len();
    if in_len < 1e-9 {
        return 0.0;
    }
    let inward_3d = inward_3d / in_len;
    let d2 = (
        inward_3d.dot(hit_patch.u_axis),
        inward_3d.dot(hit_patch.v_axis),
    );
    let d2_len = d2.0.hypot(d2.1);
    if d2_len < 1e-9 {
        return 0.0;
    }
    let inward2 = (d2.0 / d2_len, d2.1 / d2_len);
    let dp = p_edge - hit_patch.origin;
    let p2 = (dp.dot(hit_patch.u_axis), dp.dot(hit_patch.v_axis));

    let bfs_radius = 4.0 * min_wall;
    let mut visited = BTreeSet::new();
    let mut queue = std::collections::VecDeque::new();
    visited.insert(hit_patch_idx);
    queue.push_back(hit_patch_idx);

    let mut best = f64::INFINITY;
    let start_ek = edge_key(be.u, be.v);

    while let Some(cur_pid) = queue.pop_front() {
        let cur = &patches[cur_pid];
        for hbe in &cur.boundary_edges {
            let ek = edge_key(hbe.u, hbe.v);
            if ek == start_ek {
                continue;
            }
            if let Some(ap) = hbe.adj_patch {
                if hit_patch.normal.dot(patches[ap].normal) >= 0.866 {
                    if !visited.contains(&ap)
                        && dist_pt_seg_3d(p_edge, mesh.verts[hbe.u], mesh.verts[hbe.v])
                            <= bfs_radius
                    {
                        visited.insert(ap);
                        queue.push_back(ap);
                    }
                    continue;
                }
            }
            let va = mesh.verts[hbe.u] - hit_patch.origin;
            let vb = mesh.verts[hbe.v] - hit_patch.origin;
            let a2 = (va.dot(hit_patch.u_axis), va.dot(hit_patch.v_axis));
            let b2 = (vb.dot(hit_patch.u_axis), vb.dot(hit_patch.v_axis));
            if let Some(t) = ray_seg_2d(p2, inward2, a2, b2) {
                best = best.min(t);
            }
        }
    }

    if best.is_finite() {
        best
    } else {
        bfs_radius
    }
}

pub(crate) fn is_convex_corner_self_hit(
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
    let max_edge_dist = 3.0 * min_wall;
    let min_span = 2.0 * min_wall;

    for be in &patch.boundary_edges {
        if be.adj_patch != Some(hit_patch_idx) || be.adj_face.is_none() {
            continue;
        }
        let va = mesh.verts[be.u];
        let vb = mesh.verts[be.v];
        let e_vec = vb - va;
        let e_len_sq = e_vec.len_sq();
        if e_len_sq < 1e-12 {
            continue;
        }
        let e_dir = e_vec / e_len_sq.sqrt();
        if e_dir.cross(patch.normal).dot(hit_patch.normal) <= 1e-6 {
            continue;
        }
        if dist_pt_seg_3d(origin, va, vb) > max_edge_dist
            || dist_pt_seg_3d(hit.point, va, vb) > max_edge_dist
        {
            continue;
        }

        let t_seg = ((origin - va).dot(e_vec) / e_len_sq).clamp(0.05, 0.95);
        let p_edge = va + e_vec * t_seg;
        let dp_patch = p_edge - patch.origin;
        let p2_patch = (dp_patch.dot(patch.u_axis), dp_patch.dot(patch.v_axis));
        let span_patch = patch_inward_span_2d(patch, p2_patch, be);
        if span_patch < min_span {
            continue;
        }
        let span_hit =
            hit_patch_inward_span(mesh, patches, hit_patch_idx, be, p_edge, e_dir, min_wall);
        if span_hit >= min_span {
            return true;
        }
    }

    false
}

pub(crate) fn closest_pt_on_seg_3d(p: Vec3, a: Vec3, b: Vec3) -> Vec3 {
    let ab = b - a;
    let l2 = ab.len_sq();
    if l2 < 1e-12 {
        return a;
    }
    let t = ((p - a).dot(ab) / l2).clamp(0.0, 1.0);
    a + ab * t
}

pub(crate) fn is_acute_3_sided_needle(normals: &[Vec3], sin_half_limit: f64) -> bool {
    if normals.len() < 3 {
        return false;
    }
    for i in 0..normals.len() {
        let n0 = normals[i];
        if !n0.is_finite() || n0.len_sq() < 0.5 {
            continue;
        }
        for j in (i + 1)..normals.len() {
            let n1 = normals[j];
            if !n1.is_finite() || n1.len_sq() < 0.5 || n0.dot(n1) > 0.99 {
                continue;
            }
            for &n2 in &normals[(j + 1)..] {
                if !n2.is_finite() || n2.len_sq() < 0.5 {
                    continue;
                }
                let cross = (n1 - n0).cross(n2 - n0);
                let c_len = cross.len();
                if !c_len.is_finite() || c_len < 1e-6 {
                    continue;
                }
                let axis = cross / c_len;
                if n0.dot(axis).abs() > sin_half_limit {
                    continue;
                }
                let (u, v) = ortho_basis(axis);
                let p0 = (n0.dot(u), n0.dot(v));
                let p1 = (n1.dot(u), n1.dot(v));
                let p2 = (n2.dot(u), n2.dot(v));
                let c0 = p0.0 * p1.1 - p0.1 * p1.0;
                let c1 = p1.0 * p2.1 - p1.1 * p2.0;
                let c2 = p2.0 * p0.1 - p2.1 * p0.0;
                if (c0 > 1e-6 && c1 > 1e-6 && c2 > 1e-6) || (c0 < -1e-6 && c1 < -1e-6 && c2 < -1e-6)
                {
                    return true;
                }
            }
        }
    }
    false
}

pub(crate) fn is_blunt_razor_boundary_edge(
    mesh: &PolyMesh,
    patches: &[PlanarPatch],
    patch_idx: usize,
    be: &PatchBoundaryEdge,
    n_out: Vec3,
    min_wall: f64,
    cos_20: f64,
) -> bool {
    let Some(ap) = be.adj_patch else {
        return false;
    };
    if ap == patch_idx {
        return false;
    }
    let cap = &patches[ap];
    let mid3 = (mesh.verts[be.u] + mesh.verts[be.v]) * 0.5;
    let ek_start = edge_key(be.u, be.v);
    let Some(cap_be) = cap
        .boundary_edges
        .iter()
        .find(|cbe| edge_key(cbe.u, cbe.v) == ek_start)
    else {
        return false;
    };
    let dp = mid3 - cap.origin;
    let p2_cap = (dp.dot(cap.u_axis), dp.dot(cap.v_axis));
    let cap_span = patch_inward_span_2d(cap, p2_cap, cap_be);
    let max_cap_span = 1.5 * min_wall;
    if cap_span >= max_cap_span {
        return false;
    }

    let edge_len = (mesh.verts[be.v] - mesh.verts[be.u]).len();
    let mut nearby_normals = vec![n_out];
    let mut visited = BTreeSet::new();
    let mut queue = std::collections::VecDeque::new();
    visited.insert(patch_idx);
    visited.insert(ap);
    queue.push_back(ap);

    while let Some(cur_pid) = queue.pop_front() {
        let cur = &patches[cur_pid];
        for cbe in &cur.boundary_edges {
            let Some(opp_p) = cbe.adj_patch else {
                continue;
            };
            if opp_p == patch_idx || visited.contains(&opp_p) {
                continue;
            }
            let va = mesh.verts[cbe.u];
            let vb = mesh.verts[cbe.v];
            let closest = closest_pt_on_seg_3d(mid3, va, vb);
            if (closest - mid3).len() > max_cap_span {
                continue;
            }
            let opp_n = patches[opp_p].normal;
            if (closest - mid3).dot(-n_out) > 0.0 {
                if n_out.dot(opp_n) <= -cos_20 {
                    return true;
                }
                if n_out.dot(opp_n) < -0.25
                    && !nearby_normals
                        .iter()
                        .any(|&existing| existing.dot(opp_n) > 0.995)
                {
                    nearby_normals.push(opp_n);
                }
            }
            if visited.len() < 16 {
                visited.insert(opp_p);
                queue.push_back(opp_p);
            }
        }
    }
    edge_len < 2.0 * min_wall
        && is_acute_3_sided_needle(&nearby_normals, 10.0f64.to_radians().sin())
}
