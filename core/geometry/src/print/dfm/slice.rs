//! Bridge edge chains and 2D slice contour support checks.
use super::prelude::*;
use super::*;

// -----------------------------------------------------------------------------
// Bridge Chain Helpers
// -----------------------------------------------------------------------------

pub(crate) fn build_edge_chains(edges: &[(usize, usize)]) -> Vec<(Vec<usize>, bool)> {
    if edges.is_empty() {
        return Vec::new();
    }
    let mut adj: HashMap<usize, Vec<(usize, usize)>> = HashMap::new();
    for (ei, &(u, v)) in edges.iter().enumerate() {
        adj.entry(u).or_default().push((v, ei));
        adj.entry(v).or_default().push((u, ei));
    }
    let mut used = vec![false; edges.len()];
    let mut chains = Vec::new();

    // Walk open chains starting from degree-1 endpoints first
    let mut starts: Vec<usize> = adj
        .iter()
        .filter(|(_, nbrs)| nbrs.len() == 1)
        .map(|(&v, _)| v)
        .collect();
    starts.sort_unstable();

    for s in starts {
        let mut chain_verts = vec![s];
        let mut cur = s;
        loop {
            let mut next = None;
            if let Some(nbrs) = adj.get(&cur) {
                for &(nb, ei) in nbrs {
                    if !used[ei] {
                        used[ei] = true;
                        next = Some(nb);
                        break;
                    }
                }
            }
            if let Some(nb) = next {
                chain_verts.push(nb);
                cur = nb;
            } else {
                break;
            }
        }
        if chain_verts.len() >= 2 {
            let is_closed = chain_verts.first() == chain_verts.last() && chain_verts.len() >= 4;
            chains.push((chain_verts, is_closed));
        }
    }

    // Remaining closed loops or components
    let mut all_verts: Vec<usize> = adj.keys().copied().collect();
    all_verts.sort_unstable();
    for s in all_verts {
        let has_unused = adj
            .get(&s)
            .is_some_and(|nbrs| nbrs.iter().any(|&(_, ei)| !used[ei]));
        if !has_unused {
            continue;
        }
        let mut chain_verts = vec![s];
        let mut cur = s;
        loop {
            let mut next = None;
            if let Some(nbrs) = adj.get(&cur) {
                for &(nb, ei) in nbrs {
                    if !used[ei] {
                        used[ei] = true;
                        next = Some(nb);
                        break;
                    }
                }
            }
            if let Some(nb) = next {
                chain_verts.push(nb);
                cur = nb;
                if cur == s {
                    break;
                }
            } else {
                break;
            }
        }
        if chain_verts.len() >= 2 {
            let is_closed = chain_verts.first() == chain_verts.last() && chain_verts.len() >= 4;
            chains.push((chain_verts, is_closed));
        }
    }

    chains
}

// -----------------------------------------------------------------------------
// 2D Slice Contour Extraction & Winding-Number Support Check
// -----------------------------------------------------------------------------

#[derive(Clone, Copy)]
pub(crate) struct SliceSeg {
    pub(crate) p0: (f64, f64),
    pub(crate) p1: (f64, f64),
    pub(crate) face_idx: usize,
}

#[derive(Clone)]
pub(crate) struct SliceLoop {
    pub(crate) pts: Vec<(f64, f64)>,
    pub(crate) min_x: f64,
    pub(crate) min_y: f64,
    pub(crate) max_x: f64,
    pub(crate) max_y: f64,
    pub(crate) is_hole: bool,
    pub(crate) face_indices: Vec<usize>,
}

pub(crate) fn extract_slice_loops(mesh: &PolyMesh, z: f64) -> Vec<SliceLoop> {
    let mut segs: Vec<SliceSeg> = Vec::new();
    for fi in 0..mesh.faces.len() {
        for [ia, ib, ic] in mesh.triangulate_face(fi) {
            if ia >= mesh.verts.len() || ib >= mesh.verts.len() || ic >= mesh.verts.len() {
                continue;
            }
            let v = [mesh.verts[ia], mesh.verts[ib], mesh.verts[ic]];
            let d = [v[0].z - z, v[1].z - z, v[2].z - z];
            let above = [d[0] >= 0.0, d[1] >= 0.0, d[2] >= 0.0];
            let cnt = above.iter().filter(|&&b| b).count();
            if cnt == 0 || cnt == 3 {
                continue;
            }
            let mut pts = [(0.0, 0.0); 2];
            let mut k = 0usize;
            for i in 0..3 {
                let j = (i + 1) % 3;
                if above[i] != above[j] {
                    let t = d[i] / (d[i] - d[j]);
                    let p = v[i].lerp(v[j], t);
                    if k < 2 {
                        pts[k] = (p.x, p.y);
                        k += 1;
                    }
                }
            }
            if k == 2 {
                let len = (pts[1].0 - pts[0].0).hypot(pts[1].1 - pts[0].1);
                if len > 1e-8 {
                    let n = (v[1] - v[0]).cross(v[2] - v[0]);
                    let dx = pts[1].0 - pts[0].0;
                    let dy = pts[1].1 - pts[0].1;
                    let (p0, p1) = if dy * n.x - dx * n.y >= 0.0 {
                        (pts[0], pts[1])
                    } else {
                        (pts[1], pts[0])
                    };
                    segs.push(SliceSeg {
                        p0,
                        p1,
                        face_idx: fi,
                    });
                }
            }
        }
    }

    if segs.is_empty() {
        return Vec::new();
    }

    #[inline]
    fn qkey(p: (f64, f64)) -> (i64, i64) {
        ((p.0 * 1e4).round() as i64, (p.1 * 1e4).round() as i64)
    }

    let mut start_map: HashMap<(i64, i64), Vec<usize>> = HashMap::with_capacity(segs.len());
    for (idx, s) in segs.iter().enumerate() {
        start_map.entry(qkey(s.p0)).or_default().push(idx);
    }

    let mut used = vec![false; segs.len()];
    let mut loops = Vec::new();

    for start in 0..segs.len() {
        if used[start] {
            continue;
        }
        used[start] = true;
        let origin = segs[start].p0;
        let mut cur = segs[start].p1;
        let mut pts = vec![origin, cur];
        let mut face_set = BTreeSet::new();
        face_set.insert(segs[start].face_idx);

        for _ in 0..segs.len() {
            if (cur.0 - origin.0).powi(2) + (cur.1 - origin.1).powi(2) < 1e-8 {
                break;
            }
            let mut next_idx = None;
            let mut best_d2 = 1e-6;
            let (qx, qy) = qkey(cur);
            for ox in -1..=1 {
                for oy in -1..=1 {
                    if let Some(cands) =
                        start_map.get(&(qx.saturating_add(ox), qy.saturating_add(oy)))
                    {
                        for &j in cands {
                            if used[j] {
                                continue;
                            }
                            let d2 =
                                (segs[j].p0.0 - cur.0).powi(2) + (segs[j].p0.1 - cur.1).powi(2);
                            if d2 < best_d2 {
                                best_d2 = d2;
                                next_idx = Some(j);
                            }
                        }
                    }
                }
            }
            if next_idx.is_none() {
                let mut fb_d2 = 1e-4;
                for (j, seg) in segs.iter().enumerate() {
                    if used[j] {
                        continue;
                    }
                    let d2 = (seg.p0.0 - cur.0).powi(2) + (seg.p0.1 - cur.1).powi(2);
                    if d2 < fb_d2 {
                        fb_d2 = d2;
                        next_idx = Some(j);
                    }
                }
            }
            if let Some(ni) = next_idx {
                used[ni] = true;
                cur = segs[ni].p1;
                pts.push(cur);
                face_set.insert(segs[ni].face_idx);
            } else {
                break;
            }
        }

        if pts.len() >= 3
            && pts.last().is_some_and(|last| {
                (last.0 - pts[0].0).powi(2) + (last.1 - pts[0].1).powi(2) < 1e-6
            })
        {
            pts.pop();
        }
        if pts.len() < 3 {
            continue;
        }

        let mut area2 = 0.0f64;
        let mut min_x = f64::INFINITY;
        let mut min_y = f64::INFINITY;
        let mut max_x = f64::NEG_INFINITY;
        let mut max_y = f64::NEG_INFINITY;
        for i in 0..pts.len() {
            let a = pts[i];
            let b = pts[(i + 1) % pts.len()];
            area2 += a.0 * b.1 - b.0 * a.1;
            min_x = min_x.min(a.0);
            min_y = min_y.min(a.1);
            max_x = max_x.max(a.0);
            max_y = max_y.max(a.1);
        }
        let area = 0.5 * area2;
        if area.abs() <= 1e-5 {
            continue;
        }
        loops.push(SliceLoop {
            pts,
            min_x,
            min_y,
            max_x,
            max_y,
            is_hole: area < 0.0,
            face_indices: face_set.into_iter().collect(),
        });
    }

    loops
}

#[inline]
pub(crate) fn is_left(a: (f64, f64), b: (f64, f64), q: (f64, f64)) -> f64 {
    (b.0 - a.0) * (q.1 - a.1) - (q.0 - a.0) * (b.1 - a.1)
}

pub(crate) fn winding_number_loop(q: (f64, f64), lp: &SliceLoop) -> i32 {
    if q.0 < lp.min_x - 1e-6
        || q.0 > lp.max_x + 1e-6
        || q.1 < lp.min_y - 1e-6
        || q.1 > lp.max_y + 1e-6
    {
        return 0;
    }
    let mut wn = 0i32;
    let n = lp.pts.len();
    for i in 0..n {
        let a = lp.pts[i];
        let b = lp.pts[(i + 1) % n];
        if a.1 <= q.1 {
            if b.1 > q.1 && is_left(a, b, q) > 0.0 {
                wn += 1;
            }
        } else if b.1 <= q.1 && is_left(a, b, q) < 0.0 {
            wn -= 1;
        }
    }
    wn
}

pub(crate) fn point_in_slice_solid(q: (f64, f64), prev_loops: &[SliceLoop]) -> bool {
    let mut w_sum = 0i32;
    for lp in prev_loops {
        w_sum += winding_number_loop(q, lp);
    }
    w_sum > 0
}

pub(crate) fn interior_point_of_loop(lp: &SliceLoop) -> Option<(f64, f64)> {
    let y_mid = 0.5 * (lp.min_y + lp.max_y);
    let mut xs = Vec::new();
    let n = lp.pts.len();
    for i in 0..n {
        let a = lp.pts[i];
        let b = lp.pts[(i + 1) % n];
        if (a.1 <= y_mid && b.1 > y_mid) || (b.1 <= y_mid && a.1 > y_mid) {
            let t = (y_mid - a.1) / (b.1 - a.1);
            xs.push(a.0 + t * (b.0 - a.0));
        }
    }
    xs.sort_by(|a, b| a.total_cmp(b));
    if xs.len() >= 2 {
        Some((0.5 * (xs[0] + xs[1]), y_mid))
    } else {
        let cx = lp.pts.iter().map(|p| p.0).sum::<f64>() / (n as f64);
        let cy = lp.pts.iter().map(|p| p.1).sum::<f64>() / (n as f64);
        Some((cx, cy))
    }
}

pub(crate) fn segs_intersect_2d(
    a: (f64, f64),
    b: (f64, f64),
    c: (f64, f64),
    d: (f64, f64),
) -> bool {
    let ab_max_x = a.0.max(b.0);
    let ab_min_x = a.0.min(b.0);
    let cd_max_x = c.0.max(d.0);
    let cd_min_x = c.0.min(d.0);
    if ab_max_x < cd_min_x - 1e-6 || cd_max_x < ab_min_x - 1e-6 {
        return false;
    }
    let ab_max_y = a.1.max(b.1);
    let ab_min_y = a.1.min(b.1);
    let cd_max_y = c.1.max(d.1);
    let cd_min_y = c.1.min(d.1);
    if ab_max_y < cd_min_y - 1e-6 || cd_max_y < ab_min_y - 1e-6 {
        return false;
    }
    let d1 = is_left(c, d, a);
    let d2 = is_left(c, d, b);
    let d3 = is_left(a, b, c);
    let d4 = is_left(a, b, d);
    ((d1 > 0.0 && d2 < 0.0) || (d1 < 0.0 && d2 > 0.0))
        && ((d3 > 0.0 && d4 < 0.0) || (d3 < 0.0 && d4 > 0.0))
}

pub(crate) fn is_loop_supported_by_prev(
    lp: &SliceLoop,
    cur_loops: &[SliceLoop],
    prev_loops: &[SliceLoop],
    support_tol: f64,
) -> bool {
    let mut aabb_overlap_prev = Vec::new();
    for (idx, prev) in prev_loops.iter().enumerate() {
        if !prev.is_hole
            && lp.max_x >= prev.min_x - support_tol
            && lp.min_x <= prev.max_x + support_tol
            && lp.max_y >= prev.min_y - support_tol
            && lp.min_y <= prev.max_y + support_tol
        {
            aabb_overlap_prev.push(idx);
        }
    }
    if aabb_overlap_prev.is_empty() {
        return false;
    }

    // Sample up to 32 vertices + 1 scanline interior point
    let step = (lp.pts.len() / 32).max(1);
    let mut samples: Vec<(f64, f64)> = lp.pts.iter().step_by(step).copied().collect();
    if let Some(ip) = interior_point_of_loop(lp) {
        samples.push(ip);
    }

    for &q in &samples {
        if point_in_slice_solid(q, prev_loops) {
            return true;
        }
        for &pi in &aabb_overlap_prev {
            let prev = &prev_loops[pi];
            for i in 0..prev.pts.len() {
                let a = prev.pts[i];
                let b = prev.pts[(i + 1) % prev.pts.len()];
                if dist_pt_seg_2d(q, a, b) <= support_tol {
                    return true;
                }
            }
        }
    }

    // Check whether any solid point of prev_loops supports lp from underneath (covers wide flanges & hollow flanged pipes)
    for &pi in &aabb_overlap_prev {
        let prev = &prev_loops[pi];
        let p_step = (prev.pts.len() / 32).max(1);
        let mut p_samples: Vec<(f64, f64)> = prev.pts.iter().step_by(p_step).copied().collect();
        if let Some(ip) = interior_point_of_loop(prev) {
            if point_in_slice_solid(ip, prev_loops) {
                p_samples.push(ip);
            }
        }
        for &q in &p_samples {
            if winding_number_loop(q, lp) > 0 && point_in_slice_solid(q, cur_loops) {
                return true;
            }
        }
    }

    // Check crossing edges (thin crossing ribs)
    for &pi in &aabb_overlap_prev {
        let prev = &prev_loops[pi];
        for i in 0..lp.pts.len() {
            let a = lp.pts[i];
            let b = lp.pts[(i + 1) % lp.pts.len()];
            for j in 0..prev.pts.len() {
                let c = prev.pts[j];
                let d = prev.pts[(j + 1) % prev.pts.len()];
                if segs_intersect_2d(a, b, c, d) {
                    return true;
                }
            }
        }
    }

    false
}
