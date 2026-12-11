//! B-Rep region loop assembly (fan tracing, outer-loop selection, apex lifting).
use crate::analytic::{ortho_ref_dir, AnalyticSurface};
use crate::math::Vec3;
use crate::mesh::PolyMesh;
use std::collections::{BTreeMap, HashMap};

use super::types::{BRepLoop, DirChain, WorkTri};

pub(crate) fn dominant_region_mat(region_tris: &[usize], tris: &[WorkTri]) -> u16 {
    let first = region_tris.first().map(|&ti| tris[ti].mat_id).unwrap_or(0);
    if region_tris.iter().all(|&ti| tris[ti].mat_id == first) {
        return first;
    }
    let mut counts: BTreeMap<u16, usize> = BTreeMap::new();
    for &ti in region_tris {
        *counts.entry(tris[ti].mat_id).or_insert(0) += 1;
    }
    counts
        .into_iter()
        .max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(&a.0)))
        .map(|(m, _)| m)
        .unwrap_or(first)
}

/// Walk the manifold triangle fan of `rl` around vertex `v`, arriving via interior edge `(u -> v)`,
/// until hitting the outgoing boundary half-edge `(v -> w)` of `rl`.
pub(crate) fn trace_fan_next(
    tris: &[WorkTri],
    half_edge_tri: &HashMap<(usize, usize), usize>,
    tri_region: &[usize],
    rl: usize,
    mut u: usize,
    v: usize,
) -> Option<usize> {
    let mut ti = *half_edge_tri.get(&(u, v))?;
    for _ in 0..256 {
        if tri_region[ti] != rl {
            return None;
        }
        let tv = tris[ti].v;
        let x = if tv[0] == u && tv[1] == v {
            tv[2]
        } else if tv[1] == u && tv[2] == v {
            tv[0]
        } else if tv[2] == u && tv[0] == v {
            tv[1]
        } else {
            return None;
        };
        let twin_ti = *half_edge_tri.get(&(x, v))?;
        if tri_region[twin_ti] != rl {
            return Some(x);
        }
        u = x;
        ti = twin_ti;
    }
    None
}

/// Assemble a region's directed B-Rep edge chains into disjoint closed `BRepLoop`s.
#[expect(
    clippy::too_many_arguments,
    reason = "STEP curve emission takes surface pair, witness endpoints, and writer state"
)]
pub(crate) fn assemble_region_loops(
    rl: usize,
    dir_chains: &[DirChain],
    oriented_chains: &[(usize, bool, usize, usize)],
    snapped_vert: &HashMap<usize, Vec3>,
    mesh: &PolyMesh,
    tris: &[WorkTri],
    half_edge_tri: &HashMap<(usize, usize), usize>,
    tri_region: &[usize],
) -> Option<Vec<BRepLoop>> {
    let n = dir_chains.len();
    let mut used = vec![false; n];
    // Map `(first_vert, second_vert)` -> chain index for exact fan-driven continuation at pinch verts.
    let mut start_he_to_chain: HashMap<(usize, usize), usize> = HashMap::with_capacity(n);
    for (ci, ch) in dir_chains.iter().enumerate() {
        start_he_to_chain.insert((ch.verts[0], ch.verts[1]), ci);
    }

    let mut loops = Vec::new();
    for start_ci in 0..n {
        if used[start_ci] {
            continue;
        }
        let mut loop_edges = Vec::new();
        let mut sample_pts = Vec::new();
        let start_v = oriented_chains[start_ci].2;
        let mut ci = start_ci;
        loop {
            if used[ci] {
                return None;
            }
            used[ci] = true;
            let (e_idx, ss, _, v_end) = oriented_chains[ci];
            loop_edges.push((e_idx, ss));
            let cv = &dir_chains[ci].verts;
            for (k, &vi) in cv.iter().enumerate() {
                if k + 1 == cv.len() {
                    continue;
                }
                let pt = snapped_vert.get(&vi).copied().unwrap_or(mesh.verts[vi]);
                sample_pts.push(pt);
            }
            if v_end == start_v {
                break;
            }
            // Find the exact next outgoing half-edge at `v_end` by fanning across `rl`'s triangles.
            let prev_v = cv[cv.len() - 2];
            let next_v = trace_fan_next(tris, half_edge_tri, tri_region, rl, prev_v, v_end)?;
            ci = *start_he_to_chain.get(&(v_end, next_v))?;
        }
        loops.push(BRepLoop {
            edges: loop_edges,
            sample_pts,
        });
    }
    Some(loops)
}

/// Choose which loop on an `ADVANCED_FACE` should be marked `FACE_OUTER_BOUND`.
///
/// For planes, computes 2D signed area around the face's outward normal: the positive-area (CCW)
/// loop with largest area is the outer boundary, while negative-area (CW) loops are inner holes.
/// For curved surfaces, picks the loop with the largest 3D bounding extent.
pub(crate) fn pick_outer_loop_index(
    surf: &AnalyticSurface,
    same_sense: bool,
    loops: &[BRepLoop],
) -> Option<usize> {
    if loops.len() == 1 {
        return Some(0);
    }
    if let AnalyticSurface::Plane {
        origin,
        normal,
        ref_dir,
    } = *surf
    {
        let n = if same_sense { normal } else { -normal };
        let u_ax = ortho_ref_dir(n, Some(ref_dir));
        let v_ax = n.cross(u_ax).normalized();
        let mut best_pos: Option<(usize, f64)> = None;
        for (li, lp) in loops.iter().enumerate() {
            let m = lp.sample_pts.len();
            if m < 3 {
                continue;
            }
            let mut area2 = 0.0;
            for i in 0..m {
                let a = lp.sample_pts[i] - origin;
                let b = lp.sample_pts[(i + 1) % m] - origin;
                let (ax, ay) = (a.dot(u_ax), a.dot(v_ax));
                let (bx, by) = (b.dot(u_ax), b.dot(v_ax));
                area2 += ax * by - ay * bx;
            }
            if area2 > 0.0 && best_pos.is_none_or(|bp| area2 > bp.1) {
                best_pos = Some((li, area2));
            }
        }
        return best_pos.map(|(idx, _)| idx).or(Some(0));
    }

    // Curved surfaces (e.g. cylinder with 2 cap loops + side holes): pick largest spatial span.
    let mut best_i = 0usize;
    let mut best_span = -1.0_f64;
    for (li, lp) in loops.iter().enumerate() {
        let mut bb = crate::math::Aabb::empty();
        for &p in &lp.sample_pts {
            bb.include(p);
        }
        let span = if bb.is_valid() { bb.size().len() } else { 0.0 };
        if span > best_span {
            best_span = span;
            best_i = li;
        }
    }
    Some(best_i)
}

/// Detect an interior singular cone apex (radius == 0) not lying on any boundary edge so it can be
/// emitted as an ISO 10303-21 `VERTEX_LOOP`.
pub(crate) fn find_interior_singular_apex(
    surf: &AnalyticSurface,
    region_tris: &[usize],
    tris: &[WorkTri],
    mesh: &PolyMesh,
    is_brep_vert: &[bool],
    char_len: f64,
) -> Option<Vec3> {
    let AnalyticSurface::Cone {
        origin,
        axis,
        base_radius,
        semi_angle,
        ..
    } = *surf
    else {
        return None;
    };
    let apex = origin - axis * (base_radius / semi_angle.tan());
    let tol = 1e-4 * char_len;
    for &ti in region_tris {
        for &vi in &tris[ti].v {
            if !is_brep_vert[vi] && (mesh.verts[vi] - apex).len() <= tol {
                return Some(apex);
            }
        }
    }
    None
}
