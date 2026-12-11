//! Multi-shell overlap and mesh self-intersection detection.
use super::prelude::*;
use super::*;

pub(crate) fn connected_face_groups(mesh: &PolyMesh) -> Vec<Vec<usize>> {
    let n_faces = mesh.faces.len();
    // 1. Sort-based face-edge Union-Find to partition connected shell components
    let mut edges: Vec<(u32, u32, u32)> = Vec::with_capacity(n_faces * 4);
    for (fi, f) in mesh.faces.iter().enumerate() {
        let n = f.verts.len();
        let fi32 = fi as u32;
        for i in 0..n {
            let u = f.verts[i];
            let v = f.verts[(i + 1) % n];
            if u != v {
                let (a, b) = if u < v {
                    (u as u32, v as u32)
                } else {
                    (v as u32, u as u32)
                };
                edges.push((a, b, fi32));
            }
        }
    }
    edges.sort_unstable_by_key(|&(a, b, _)| ((a as u64) << 32) | (b as u64));

    let mut parent: Vec<u32> = (0..n_faces as u32).collect();
    let find = |parent: &mut [u32], mut x: u32| -> u32 {
        while parent[x as usize] != x {
            let gp = parent[parent[x as usize] as usize];
            parent[x as usize] = gp;
            x = gp;
        }
        x
    };
    let mut i = 0;
    let m = edges.len();
    while i < m {
        let (u, v, f0) = edges[i];
        let mut j = i + 1;
        while j < m && edges[j].0 == u && edges[j].1 == v {
            let ra = find(&mut parent, f0);
            let rb = find(&mut parent, edges[j].2);
            if ra != rb {
                parent[rb as usize] = ra;
            }
            j += 1;
        }
        i = j;
    }

    let mut root_to_cid = vec![u32::MAX; n_faces];
    let mut comp_faces: Vec<Vec<usize>> = Vec::new();
    for fi in 0..n_faces {
        let r = find(&mut parent, fi as u32) as usize;
        if root_to_cid[r] == u32::MAX {
            root_to_cid[r] = comp_faces.len() as u32;
            comp_faces.push(Vec::new());
        }
        comp_faces[root_to_cid[r] as usize].push(fi);
    }

    comp_faces
}

/// Fast per-component AABB + BVH inter-shell overlap check for multi-component meshes.
/// Zero cost for single-component meshes; cleanly permits valid negative-volume inner cavities
/// (e.g. closed `shell(..., open_top=false)`) whose triangles do not intersect the outer shell.
pub fn has_overlapping_components(mesh: &PolyMesh) -> bool {
    check_overlapping_components(mesh) == OverlapCheck::Overlap
}

/// Multi-shell overlap check in near-linear time: shells are labelled by union-find, then a
/// single triangle BVH finds candidate pairs across shells. A work budget bounds pathological
/// layouts; when it runs out the result is `Unverified` instead of a multi-minute stall.
pub fn check_overlapping_components(mesh: &PolyMesh) -> OverlapCheck {
    let n_faces = mesh.faces.len();
    if n_faces < 2 {
        return OverlapCheck::Clear;
    }

    let comp_faces = connected_face_groups(mesh);
    let nc = comp_faces.len();
    if nc <= 1 {
        return OverlapCheck::Clear;
    }

    // 2. Per-component scale-invariant signed compactness (vol / area^1.5) and global bounds.
    //    Computing per component in local normalized coordinates prevents micro-scale underflow,
    //    macro-scale overflow, and distant-origin precision loss.
    let mut comp_vols: Vec<f64> = Vec::with_capacity(nc);
    let mut global_bb = Aabb::empty();
    for c_faces in &comp_faces {
        let mut comp_bb = Aabb::empty();
        for &fi in c_faces {
            for &vi in &mesh.faces[fi].verts {
                let p = mesh.verts[vi];
                comp_bb.include(p);
                global_bb.include(p);
            }
        }
        if !comp_bb.is_valid() {
            comp_vols.push(0.0);
            continue;
        }
        let c_ext = comp_bb.size().x.max(comp_bb.size().y).max(comp_bb.size().z);
        if !c_ext.is_finite() || c_ext <= 0.0 {
            comp_vols.push(0.0);
            continue;
        }
        let c_orig = comp_bb.min;
        let c_inv = 1.0 / c_ext;
        let mut vol6 = 0.0;
        let mut area2 = 0.0;
        for &fi in c_faces {
            for [a, b, c] in mesh.triangulate_face(fi) {
                let va = (mesh.verts[a] - c_orig) * c_inv;
                let vb = (mesh.verts[b] - c_orig) * c_inv;
                let vc = (mesh.verts[c] - c_orig) * c_inv;
                vol6 += va.dot(vb.cross(vc));
                area2 += (vb - va).cross(vc - va).len();
            }
        }
        let area = 0.5 * area2;
        let compactness = if area > 0.0 && area.is_finite() && vol6.is_finite() {
            (vol6 / 6.0) / area.powf(1.5)
        } else {
            0.0
        };
        comp_vols.push(compactness);
    }
    if !global_bb.is_valid() {
        return OverlapCheck::Clear;
    }

    // 3. One BVH over every triangle (tagged with its shell id) instead of a shell-pair loop:
    //    O(T log T + candidate pairs). A first pass runs in world axes; if thin diagonal shells
    //    make the axis-aligned boxes useless, retry in the dominant edge frame, then deterministic
    //    45-degree / golden-angle orthonormal fallback frames (handling isotropic +/-45 deg fins).
    if let Some(r) = overlap_pass(
        mesh,
        &comp_faces,
        &comp_vols,
        &global_bb,
        None,
        OVERLAP_WORLD_BUDGET,
    ) {
        return r;
    }
    let frame = dominant_edge_frame(mesh);
    if let Some(r) = overlap_pass(
        mesh,
        &comp_faces,
        &comp_vols,
        &global_bb,
        Some(frame),
        OVERLAP_WORLD_BUDGET,
    ) {
        return r;
    }
    for fb in fallback_overlap_frames() {
        if let Some(r) = overlap_pass(
            mesh,
            &comp_faces,
            &comp_vols,
            &global_bb,
            Some(fb),
            OVERLAP_WORLD_BUDGET,
        ) {
            return r;
        }
    }
    match overlap_pass(
        mesh,
        &comp_faces,
        &comp_vols,
        &global_bb,
        Some(frame),
        OVERLAP_FRAME_BUDGET,
    ) {
        Some(r) => r,
        None => OverlapCheck::Unverified,
    }
}

/// Outcome of the multi-shell overlap check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverlapCheck {
    /// No two shells cross, overlap or contain each other.
    Clear,
    /// At least two shells cross, overlap coplanar, or one solid sits inside another.
    Overlap,
    /// The work budget ran out before the mesh could be cleared (pathological shell layout).
    Unverified,
}

/// Candidate triangle-pair / BVH-node visits allowed for the world-axis pass.
pub(crate) const OVERLAP_WORLD_BUDGET: u64 = 6_000_000;
/// Candidate visits allowed for the retry in the dominant-direction frame.
pub(crate) const OVERLAP_FRAME_BUDGET: u64 = 40_000_000;

/// Orthonormal frame whose first axis is the dominant direction of the mesh's longest
/// triangle edges (power iteration on their length-weighted covariance). Deterministic.
pub(crate) fn dominant_edge_frame(mesh: &PolyMesh) -> [Vec3; 3] {
    let mut c = [[0.0f64; 3]; 3];
    for fi in 0..mesh.faces.len() {
        for [a, b, cc] in mesh.triangulate_face(fi) {
            let p = [mesh.verts[a], mesh.verts[b], mesh.verts[cc]];
            let mut best = Vec3::ZERO;
            for k in 0..3 {
                let e = p[(k + 1) % 3] - p[k];
                if e.len_sq() > best.len_sq() {
                    best = e;
                }
            }
            let l = best.len();
            if !l.is_finite() || l < 1e-300 {
                continue;
            }
            let d = [best.x, best.y, best.z];
            for (r, row) in c.iter_mut().enumerate() {
                let dr = d[r] / l;
                for (s, cell) in row.iter_mut().enumerate() {
                    *cell += dr * d[s];
                }
            }
        }
    }
    let mut v = Vec3::new(0.6123, 0.5231, 0.5929).normalized();
    for _ in 0..64 {
        let w = Vec3::new(
            c[0][0] * v.x + c[0][1] * v.y + c[0][2] * v.z,
            c[1][0] * v.x + c[1][1] * v.y + c[1][2] * v.z,
            c[2][0] * v.x + c[2][1] * v.y + c[2][2] * v.z,
        );
        let l = w.len();
        if !l.is_finite() || l < 1e-300 {
            break;
        }
        v = w / l;
    }
    let helper = if v.x.abs() < 0.9 {
        Vec3::new(1.0, 0.0, 0.0)
    } else {
        Vec3::new(0.0, 1.0, 0.0)
    };
    let u = v.cross(helper).normalized();
    let w = v.cross(u).normalized();
    [v, u, w]
}

/// Deterministic fallback orthonormal frames for layouts whose edge covariance is isotropic
/// (e.g. balanced +/-45 deg fins in XY, XZ, or YZ, or skewed 3D diagonals).
pub(crate) fn fallback_overlap_frames() -> [[Vec3; 3]; 4] {
    let s = std::f64::consts::FRAC_1_SQRT_2;
    let phi = 0.5 * (1.0 + 5.0_f64.sqrt());
    let g0 = Vec3::new(1.0, phi, 1.0 / phi).normalized();
    let g1 = g0.cross(Vec3::new(-phi, 1.0, 0.0)).normalized();
    let g2 = g0.cross(g1).normalized();
    [
        [
            Vec3::new(s, s, 0.0),
            Vec3::new(-s, s, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
        ],
        [
            Vec3::new(s, 0.0, s),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(-s, 0.0, s),
        ],
        [
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, s, s),
            Vec3::new(0.0, -s, s),
        ],
        [g0, g1, g2],
    ]
}

/// One pass of the multi-shell overlap check. `None` means the work budget ran out.
pub(crate) fn overlap_pass(
    mesh: &PolyMesh,
    comp_faces: &[Vec<usize>],
    comp_vols: &[f64],
    global_bb: &Aabb,
    frame: Option<[Vec3; 3]>,
    budget: u64,
) -> Option<OverlapCheck> {
    let nc = comp_faces.len();
    let extent = global_bb
        .size()
        .x
        .max(global_bb.size().y)
        .max(global_bb.size().z);
    if !extent.is_finite() || extent <= 0.0 {
        return Some(OverlapCheck::Clear);
    }
    let center = (global_bb.min + global_bb.max) * 0.5;
    let shift = if center.x.abs().max(center.y.abs()).max(center.z.abs()) > 2.0 * extent {
        center
    } else {
        Vec3::ZERO
    };
    let inv_scale = 1.0 / extent;
    let aabb_eps = 1e-6;
    let xf = |p: Vec3| -> Vec3 {
        let q = (p - shift) * inv_scale;
        match &frame {
            Some(f) => Vec3::new(q.dot(f[0]), q.dot(f[1]), q.dot(f[2])),
            None => q,
        }
    };

    // Shell id rides in `tag_idx`; `first_tri[c]` is the first triangle of shell c.
    let mut tris: Vec<Tri> = Vec::with_capacity(mesh.faces.len() * 2);
    let mut first_tri: Vec<u32> = vec![u32::MAX; nc];
    for (cid, c_faces) in comp_faces.iter().enumerate() {
        for &fi in c_faces {
            for [a, b, c] in mesh.triangulate_face(fi) {
                if let Some(t) = Tri::from_verts_rel(
                    xf(mesh.verts[a]),
                    xf(mesh.verts[b]),
                    xf(mesh.verts[c]),
                    cid as u32,
                    0,
                    0,
                ) {
                    if first_tri[cid] == u32::MAX {
                        first_tri[cid] = tris.len() as u32;
                    }
                    tris.push(t);
                }
            }
        }
    }
    let bvh = TriBvh::build(&tris);
    let mut work: u64 = 0;

    // Triangle-triangle crossing or coplanar face overlap between different shells
    let mut hits: Vec<u32> = Vec::with_capacity(32);
    for (i, ta) in tris.iter().enumerate() {
        bvh.query_aabb(&ta.aabb, aabb_eps, &mut hits);
        work += hits.len() as u64 + 1;
        for &j in &hits {
            let j = j as usize;
            if j <= i {
                continue;
            }
            let tb = &tris[j];
            if tb.tag_idx != ta.tag_idx && tris_overlap_3d(ta, tb, 1.0) {
                return Some(OverlapCheck::Overlap);
            }
        }
        if work > budget {
            return None;
        }
    }

    // Solid-inside-solid full containment (valid negative-volume inner cavities are skipped):
    // one ray per positive shell through the shared BVH, crossing parity counted per other shell.
    const RAYS: [Vec3; 3] = [
        Vec3 {
            x: 0.7310552815,
            y: 0.5178911243,
            z: 0.4442371891,
        },
        Vec3 {
            x: 0.3917284512,
            y: 0.8129471638,
            z: 0.4309184726,
        },
        Vec3 {
            x: 0.5521938476,
            y: 0.2917463851,
            z: 0.7809815432,
        },
    ];
    let n_pos = comp_vols.iter().filter(|v| **v > 1e-12).count();
    if n_pos < 2 {
        return Some(OverlapCheck::Clear);
    }
    let mut crossings: Vec<u32> = vec![0; nc];
    let mut touched: Vec<u32> = Vec::new();
    let mut stack: SmallVec<[u32; 64]> = SmallVec::new();
    for ci in 0..nc {
        if comp_vols[ci] <= 1e-12 || first_tri[ci] == u32::MAX {
            continue;
        }
        let p = tris[first_tri[ci] as usize].centroid;
        let mut resolved = false;
        for ray_dir in &RAYS {
            let inv_dir = Vec3::new(1.0 / ray_dir.x, 1.0 / ray_dir.y, 1.0 / ray_dir.z);
            for &t in &touched {
                crossings[t as usize] = 0;
            }
            touched.clear();
            let mut grazing = false;
            stack.clear();
            if !bvh.nodes.is_empty() {
                stack.push(0);
            }
            'walk: while let Some(ni) = stack.pop() {
                work += 1;
                let node = &bvh.nodes[ni as usize];
                let node_pad = 1e-4_f64.max(1e-5 * node.aabb.size().len());
                if !ray_hits_aabb_padded(p, inv_dir, &node.aabb, node_pad) {
                    continue;
                }
                if node.count > 0 {
                    let s = node.left as usize;
                    let e = s + node.count as usize;
                    for &ti in &bvh.indices[s..e] {
                        let t = &tris[ti as usize];
                        let cj = t.tag_idx as usize;
                        if cj == ci || comp_vols[cj] <= 1e-12 {
                            continue;
                        }
                        let tri_pad = 1e-4_f64.max(1e-5 * t.aabb.size().len());
                        if !ray_hits_aabb_padded(p, inv_dir, &t.aabb, tri_pad) {
                            continue;
                        }
                        match ray_tri_intersect(p, *ray_dir, t.v[0], t.v[1], t.v[2]) {
                            RayHit::Hit => {
                                if crossings[cj] == 0 {
                                    touched.push(cj as u32);
                                }
                                crossings[cj] += 1;
                            }
                            RayHit::Graze => {
                                grazing = true;
                                break 'walk;
                            }
                            RayHit::Miss => {}
                        }
                    }
                } else {
                    stack.push(node.left);
                    stack.push(node.right);
                }
            }
            if work > budget {
                return None;
            }
            if !grazing {
                resolved = true;
                break;
            }
        }
        if resolved {
            if touched.iter().any(|&t| crossings[t as usize] & 1 == 1) {
                return Some(OverlapCheck::Overlap);
            }
        } else {
            // Every ray grazed an edge or vertex: exact generalized winding number per shell.
            work += tris.len() as u64;
            if work > budget {
                return None;
            }
            let mut wn: Vec<f64> = vec![0.0; nc];
            for t in &tris {
                let cj = t.tag_idx as usize;
                if cj == ci || comp_vols[cj] <= 1e-12 {
                    continue;
                }
                wn[cj] += tri_half_solid_angle(t, p);
            }
            let inv_2pi = 1.0 / (2.0 * PI);
            if wn.iter().any(|w| (w * inv_2pi).abs() > 0.5) {
                return Some(OverlapCheck::Overlap);
            }
        }
    }

    Some(OverlapCheck::Clear)
}

/// Fast BVH-accelerated geometric self-intersection detector for a single mesh.
/// Checks every pair of non-adjacent triangles (sharing zero vertex indices and no coincident
/// vertex coordinates) whose AABBs overlap, returning `true` if any pair crosses or overlaps in 3D.
pub fn has_self_intersections(mesh: &PolyMesh) -> bool {
    check_self_intersections(mesh, u64::MAX) == OverlapCheck::Overlap
}

/// Candidate triangle-pair visits the strict/observe self-intersection check may spend.
pub const SELF_INTERSECTION_BUDGET: u64 = 40_000_000;

/// `has_self_intersections` with a work budget (candidate triangle pairs visited). Returns
/// `Unverified` when the budget runs out before the mesh could be cleared.
pub fn check_self_intersections(mesh: &PolyMesh, budget: u64) -> OverlapCheck {
    check_self_intersections_with_witness(mesh, budget).0
}

/// Same as [`check_self_intersections`], also returning the world-space midpoint of the first
/// self-intersecting triangle pair when `OverlapCheck::Overlap` is found.
pub fn check_self_intersections_with_witness(
    mesh: &PolyMesh,
    budget: u64,
) -> (OverlapCheck, Option<Vec3>) {
    // World axes first; thin diagonal geometry that defeats axis-aligned boxes gets fast
    // probes in the dominant edge frame and deterministic fallback frames before spending the
    // full budget.
    let probe = budget.min(OVERLAP_WORLD_BUDGET);
    let first = self_intersection_pass(mesh, None, probe);
    if first.0 != OverlapCheck::Unverified || budget <= OVERLAP_WORLD_BUDGET {
        return first;
    }
    let dom = dominant_edge_frame(mesh);
    let second = self_intersection_pass(mesh, Some(dom), probe);
    if second.0 != OverlapCheck::Unverified {
        return second;
    }
    for fb in fallback_overlap_frames() {
        let r = self_intersection_pass(mesh, Some(fb), probe);
        if r.0 != OverlapCheck::Unverified {
            return r;
        }
    }
    self_intersection_pass(mesh, Some(dom), budget)
}

pub(crate) fn self_intersection_pass(
    mesh: &PolyMesh,
    frame: Option<[Vec3; 3]>,
    budget: u64,
) -> (OverlapCheck, Option<Vec3>) {
    let mut work: u64 = 0;
    if mesh.faces.len() < 2 {
        return (OverlapCheck::Clear, None);
    }
    let bb = mesh.aabb();
    if !bb.is_valid() {
        return (OverlapCheck::Clear, None);
    }
    let extent = bb.size().x.max(bb.size().y).max(bb.size().z);
    if !extent.is_finite() || extent <= 0.0 {
        return (OverlapCheck::Clear, None);
    }
    let center = (bb.min + bb.max) * 0.5;
    let shift = if center.x.abs().max(center.y.abs()).max(center.z.abs()) > 2.0 * extent {
        center
    } else {
        Vec3::ZERO
    };
    let inv_scale = 1.0 / extent;
    let xf = |p: Vec3| -> Vec3 {
        let q = (p - shift) * inv_scale;
        match &frame {
            Some(f) => Vec3::new(q.dot(f[0]), q.dot(f[1]), q.dot(f[2])),
            None => q,
        }
    };
    let aabb_eps = 1e-6;
    let weld_sq = (1e-5_f64).powi(2);

    let mut tris: Vec<Tri> = Vec::with_capacity(mesh.faces.len() * 2);
    let mut tri_v: Vec<[usize; 3]> = Vec::with_capacity(mesh.faces.len() * 2);
    for fi in 0..mesh.faces.len() {
        for [a, b, c] in mesh.triangulate_face(fi) {
            if a == b || b == c || c == a {
                continue;
            }
            if let Some(t) = Tri::from_verts_rel(
                xf(mesh.verts[a]),
                xf(mesh.verts[b]),
                xf(mesh.verts[c]),
                0,
                0,
                0,
            ) {
                tris.push(t);
                tri_v.push([a, b, c]);
            }
        }
    }
    let nt = tris.len();
    if nt < 2 {
        return (OverlapCheck::Clear, None);
    }
    let bvh = TriBvh::build(&tris);
    let mut hits: Vec<u32> = Vec::with_capacity(32);

    for i in 0..nt {
        let vi = tri_v[i];
        let ti = &tris[i];
        bvh.query_aabb(&ti.aabb, aabb_eps, &mut hits);
        work = work.saturating_add(hits.len() as u64 + 1);
        if work > budget {
            return (OverlapCheck::Unverified, None);
        }
        for &j_u32 in &hits {
            let j = j_u32 as usize;
            if j <= i {
                continue;
            }
            let vj = tri_v[j];
            // Skip topologically adjacent triangles sharing any vertex
            if vi[0] == vj[0]
                || vi[0] == vj[1]
                || vi[0] == vj[2]
                || vi[1] == vj[0]
                || vi[1] == vj[1]
                || vi[1] == vj[2]
                || vi[2] == vj[0]
                || vi[2] == vj[1]
                || vi[2] == vj[2]
            {
                continue;
            }
            let tj = &tris[j];
            // Skip triangles meeting at a coincident unwelded vertex
            let mut shares_pos = false;
            'pos_chk: for p in &ti.v {
                for q in &tj.v {
                    if (*p - *q).len_sq() <= weld_sq {
                        shares_pos = true;
                        break 'pos_chk;
                    }
                }
            }
            if shares_pos {
                continue;
            }
            if tris_overlap_3d(ti, tj, 1.0) {
                let witness = (mesh.verts[vi[0]]
                    + mesh.verts[vi[1]]
                    + mesh.verts[vi[2]]
                    + mesh.verts[vj[0]]
                    + mesh.verts[vj[1]]
                    + mesh.verts[vj[2]])
                    * (1.0 / 6.0);
                return (OverlapCheck::Overlap, Some(witness));
            }
        }
    }
    (OverlapCheck::Clear, None)
}
