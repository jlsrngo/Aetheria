//! Chart segmentation (dihedral seams, concave split, boundary checks).
use crate::math::Vec3;
use crate::mesh::{edge_key, PolyMesh};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};

use super::types::{count_non_manifold_edges, UvMeshPrep, UvStats};

/// Split a face list into face-edge-connected components so no UV chart ever has disconnected islands.
pub(crate) fn split_connected_components(
    faces: &[usize],
    face_nbrs: &[Vec<usize>],
) -> Vec<Vec<usize>> {
    let set: HashSet<usize> = faces.iter().copied().collect();
    let mut seen: HashSet<usize> = HashSet::with_capacity(faces.len());
    let mut comps = Vec::new();
    let mut q = VecDeque::new();
    for &start in faces {
        if !seen.insert(start) {
            continue;
        }
        q.push_back(start);
        let mut comp = Vec::new();
        while let Some(fi) = q.pop_front() {
            comp.push(fi);
            for &nb in &face_nbrs[fi] {
                if set.contains(&nb) && seen.insert(nb) {
                    q.push_back(nb);
                }
            }
        }
        comps.push(comp);
    }
    comps
}

/// Segment mesh faces into smooth dihedral-angle charts (`<= angle_deg`) using:
/// - Area-sorted flood-fill seeding + running area-weighted average normal (from `hullyeah`)
/// - Fold-free small-island absorption (merges tiny `<= 4`-face / `< 1.5%`-area slivers cleanly)
/// - Open topological disk enforcement (zero closed-shell foldovers)
pub(crate) fn segment_charts(
    mesh: &PolyMesh,
    prep: &UvMeshPrep,
    angle_deg: f64,
    seed_dot_min: f64,
    absorb_small: bool,
    seams: &std::collections::BTreeSet<(usize, usize)>,
) -> Vec<Vec<usize>> {
    let nf = mesh.faces.len();
    let cos_thresh = angle_deg.clamp(5.0, 179.0).to_radians().cos();
    let face_n = &prep.face_n;
    let face_a = &prep.face_a;
    // K-MAT1: manual seams remove the shared-edge adjacency entirely, so no
    // flood-fill or absorption pass can ever cross a seam (Blender `BM_ELEM_SEAM`).
    let has_seam = |fi: usize, nb: usize| -> bool {
        if seams.is_empty() {
            return false;
        }
        let fa = &mesh.faces[fi].verts;
        let fb = &mesh.faces[nb].verts;
        let mut shared: [usize; 2] = [usize::MAX; 2];
        let mut n = 0usize;
        for a in fa.iter() {
            if fb.contains(a) {
                if n < 2 {
                    shared[n] = *a;
                }
                n += 1;
            }
        }
        n == 2 && seams.contains(&super::types::UnwrapOptions::seam(shared[0], shared[1]))
    };
    let filtered_nbrs: Vec<Vec<usize>> = if seams.is_empty() {
        prep.face_nbrs.clone()
    } else {
        prep.face_nbrs
            .iter()
            .enumerate()
            .map(|(fi, nbrs)| nbrs.iter().copied().filter(|&nb| !has_seam(fi, nb)).collect())
            .collect()
    };
    let face_nbrs = &filtered_nbrs;

    // Seed flood-fill from largest-area faces first so major surfaces claim coherent charts
    let mut seed_order: Vec<usize> = (0..nf).collect();
    seed_order.sort_by(|&a, &b| face_a[b].total_cmp(&face_a[a]).then_with(|| a.cmp(&b)));

    let mut face_chart = vec![usize::MAX; nf];
    let mut raw_charts: Vec<Vec<usize>> = Vec::new();
    let mut chart_avg_n: Vec<Vec3> = Vec::new();
    let mut q = VecDeque::new();

    for start in seed_order {
        if face_chart[start] != usize::MAX || face_n[start].len_sq() <= 1e-18 {
            continue;
        }
        let cid = raw_charts.len();
        face_chart[start] = cid;
        q.push_back(start);
        let mut chart = Vec::new();
        let seed_n = face_n[start];
        let mut avg_n = Vec3::ZERO;
        while let Some(fi) = q.pop_front() {
            chart.push(fi);
            avg_n += face_n[fi] * face_a[fi].max(1e-12);
            let cur_n = if avg_n.len_sq() > 1e-18 {
                avg_n.normalized()
            } else {
                seed_n
            };
            for &nb in &face_nbrs[fi] {
                if face_chart[nb] != usize::MAX {
                    continue;
                }
                // Attach collinear/micro-sliver stitch faces directly to their neighboring chart
                if face_n[nb].len_sq() <= 1e-18 {
                    face_chart[nb] = cid;
                    chart.push(nb);
                    continue;
                }
                // Local dihedral smoothness + bounded angular drift against both seed and running mean
                if face_n[fi].dot(face_n[nb]) >= cos_thresh
                    && seed_n.dot(face_n[nb]) >= seed_dot_min
                    && cur_n.dot(face_n[nb]) >= seed_dot_min * 0.90
                {
                    face_chart[nb] = cid;
                    q.push_back(nb);
                }
            }
        }
        raw_charts.push(chart);
        chart_avg_n.push(avg_n);
    }
    // Any isolated degenerate faces not adjacent to a valid face get their own fallback chart
    for (start, slot) in face_chart.iter_mut().enumerate() {
        if *slot == usize::MAX {
            let cid = raw_charts.len();
            *slot = cid;
            raw_charts.push(vec![start]);
            chart_avg_n.push(face_n[start] * face_a[start].max(1e-12));
        }
    }

    // Fold-free small-island absorption (up to 3 passes): absorb tiny fragmented charts
    // (<= 4 faces or < 1.5% mesh area) into their best normal-aligned neighbor when fold-free.
    let min_absorb_area = prep.total_area * 0.015;
    let absorb_cos = (seed_dot_min * 0.70).max(0.35);
    for _pass in 0..(if absorb_small { 3 } else { 0 }) {
        let mut merged_any = false;
        let num_c = raw_charts.len();
        for cid in 0..num_c {
            if raw_charts[cid].is_empty() {
                continue;
            }
            let c_area: f64 = raw_charts[cid].iter().map(|&fi| face_a[fi]).sum();
            if raw_charts[cid].len() > 4 && c_area >= min_absorb_area {
                continue;
            }
            let my_n = if chart_avg_n[cid].len_sq() > 1e-18 {
                chart_avg_n[cid].normalized()
            } else {
                continue;
            };
            let mut best_nbr: Option<(usize, f64)> = None;
            for &fi in &raw_charts[cid] {
                for &nb_f in &face_nbrs[fi] {
                    let nb_c = face_chart[nb_f];
                    if nb_c == cid || nb_c == usize::MAX || raw_charts[nb_c].is_empty() {
                        continue;
                    }
                    if chart_avg_n[nb_c].len_sq() <= 1e-18 {
                        continue;
                    }
                    // Never merge across a sharp CAD crease (> angle_deg)
                    if face_n[fi].len_sq() > 1e-18
                        && face_n[nb_f].len_sq() > 1e-18
                        && face_n[fi].dot(face_n[nb_f]) < cos_thresh
                    {
                        continue;
                    }
                    let nb_n = chart_avg_n[nb_c].normalized();
                    let d = my_n.dot(nb_n);
                    if d > absorb_cos && best_nbr.is_none_or(|(_, bd)| d > bd) {
                        best_nbr = Some((nb_c, d));
                    }
                }
            }
            if let Some((dst, _)) = best_nbr {
                let sum_n = chart_avg_n[dst] + chart_avg_n[cid];
                if sum_n.len_sq() <= 1e-18 {
                    continue;
                }
                let cand_avg = sum_n.normalized();
                let fold_free = raw_charts[cid]
                    .iter()
                    .all(|&fi| face_n[fi].len_sq() <= 1e-18 || face_n[fi].dot(cand_avg) > 0.25)
                    && raw_charts[dst]
                        .iter()
                        .all(|&fi| face_n[fi].len_sq() <= 1e-18 || face_n[fi].dot(cand_avg) > 0.25);
                if fold_free {
                    let moved = std::mem::take(&mut raw_charts[cid]);
                    let moved_n = chart_avg_n[cid];
                    for &fi in &moved {
                        face_chart[fi] = dst;
                    }
                    raw_charts[dst].extend(moved);
                    chart_avg_n[dst] += moved_n;
                    merged_any = true;
                }
            }
        }
        if !merged_any {
            break;
        }
    }

    let mut out = Vec::with_capacity(raw_charts.len() * 2);
    let mut work: VecDeque<(Vec<usize>, usize)> = raw_charts
        .into_iter()
        .filter(|c| !c.is_empty())
        .map(|c| (c, 0))
        .collect();
    while let Some((chart, depth)) = work.pop_front() {
        if chart.len() <= 2 || depth >= 2 || has_chart_boundary(mesh, &chart) {
            out.push(chart);
            continue;
        }
        let mut bb_min = Vec3::splat(f64::INFINITY);
        let mut bb_max = Vec3::splat(f64::NEG_INFINITY);
        let mut mean_c = Vec3::ZERO;
        for &fi in &chart {
            let c = prep.face_c[fi];
            bb_min = bb_min.min(c);
            bb_max = bb_max.max(c);
            mean_c += c;
        }
        mean_c = mean_c / (chart.len() as f64);
        let ext = bb_max - bb_min;
        let axis = if ext.x >= ext.y && ext.x >= ext.z {
            0
        } else if ext.y >= ext.z {
            1
        } else {
            2
        };
        let split_val = mean_c.to_array()[axis];
        let mut left = Vec::new();
        let mut right = Vec::new();
        for &fi in &chart {
            if prep.face_c[fi].to_array()[axis] <= split_val {
                left.push(fi);
            } else {
                right.push(fi);
            }
        }
        if left.is_empty() || right.is_empty() {
            let mid = chart.len() / 2;
            left = chart[..mid].to_vec();
            right = chart[mid..].to_vec();
        }
        for half in [left, right] {
            if !half.is_empty() {
                for comp in split_connected_components(&half, face_nbrs) {
                    work.push_back((comp, depth + 1));
                }
            }
        }
    }
    out
}

fn has_chart_boundary(mesh: &PolyMesh, faces: &[usize]) -> bool {
    let mut ec: HashMap<(usize, usize), usize> = HashMap::with_capacity(faces.len() * 3);
    for &fi in faces {
        let vs = &mesh.faces[fi].verts;
        let k = vs.len();
        for i in 0..k {
            *ec.entry(edge_key(vs[i], vs[(i + 1) % k])).or_insert(0) += 1;
        }
    }
    ec.values().any(|&c| c == 1)
}

pub(crate) fn seg_cross_strict(a: [f64; 2], b: [f64; 2], c: [f64; 2], d: [f64; 2]) -> bool {
    let orient = |p: [f64; 2], q: [f64; 2], r: [f64; 2]| -> f64 {
        (q[0] - p[0]) * (r[1] - p[1]) - (q[1] - p[1]) * (r[0] - p[0])
    };
    let o1 = orient(a, b, c);
    let o2 = orient(a, b, d);
    let o3 = orient(c, d, a);
    let o4 = orient(c, d, b);
    const EPS: f64 = 1e-10;
    ((o1 > EPS && o2 < -EPS) || (o1 < -EPS && o2 > EPS))
        && ((o3 > EPS && o4 < -EPS) || (o3 < -EPS && o4 > EPS))
}

pub(crate) fn pt_in_tri_strict(p: [f64; 2], a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> bool {
    let orient = |u: [f64; 2], v: [f64; 2], w: [f64; 2]| -> f64 {
        (v[0] - u[0]) * (w[1] - u[1]) - (v[1] - u[1]) * (w[0] - u[0])
    };
    let d1 = orient(a, b, p);
    let d2 = orient(b, c, p);
    let d3 = orient(c, a, p);
    const EPS: f64 = 1e-10;
    (d1 > EPS && d2 > EPS && d3 > EPS) || (d1 < -EPS && d2 < -EPS && d3 < -EPS)
}

/// Collect chart-local triangulated indices for `ch`.
pub(crate) fn collect_chart_tris(mesh: &PolyMesh, ch: &super::types::Chart) -> Vec<[usize; 3]> {
    let mut tris = Vec::new();
    for (lfi, &fi) in ch.faces.iter().enumerate() {
        let lv = &ch.face_local_verts[lfi];
        for [ca, cb, cc] in mesh.triangulate_face_corners(fi) {
            tris.push([lv[ca], lv[cb], lv[cc]]);
        }
    }
    tris
}

/// Detect intra-chart 2D triangle-triangle overlap (segment crossing or vertex
/// containment) even when every triangle has positive signed area (`E9`).
pub(crate) fn chart_has_2d_overlap(
    tris: &[[usize; 3]],
    uvs: &[[f64; 2]],
    skip_shared_verts: bool,
) -> bool {
    let n = tris.len();
    if n < 2 || n > 2048 {
        return false;
    }
    let mut bboxes: Vec<[f64; 4]> = Vec::with_capacity(n);
    for &[a, b, c] in tris {
        let (pa, pb, pc) = (uvs[a], uvs[b], uvs[c]);
        bboxes.push([
            pa[0].min(pb[0]).min(pc[0]),
            pa[1].min(pb[1]).min(pc[1]),
            pa[0].max(pb[0]).max(pc[0]),
            pa[1].max(pb[1]).max(pc[1]),
        ]);
    }
    for i in 0..n {
        let ti = tris[i];
        let bi = bboxes[i];
        let pi = [uvs[ti[0]], uvs[ti[1]], uvs[ti[2]]];
        for j in (i + 1)..n {
            let bj = bboxes[j];
            if bi[2] <= bj[0] + 1e-10
                || bj[2] <= bi[0] + 1e-10
                || bi[3] <= bj[1] + 1e-10
                || bj[3] <= bi[1] + 1e-10
            {
                continue;
            }
            let tj = tris[j];
            if skip_shared_verts
                && (ti[0] == tj[0]
                    || ti[0] == tj[1]
                    || ti[0] == tj[2]
                    || ti[1] == tj[0]
                    || ti[1] == tj[1]
                    || ti[1] == tj[2]
                    || ti[2] == tj[0]
                    || ti[2] == tj[1]
                    || ti[2] == tj[2])
            {
                continue;
            }
            let pj = [uvs[tj[0]], uvs[tj[1]], uvs[tj[2]]];
            for ei in 0..3 {
                let (ia, ib) = (pi[ei], pi[(ei + 1) % 3]);
                for ej in 0..3 {
                    let (ja, jb) = (pj[ej], pj[(ej + 1) % 3]);
                    if seg_cross_strict(ia, ib, ja, jb) {
                        return true;
                    }
                }
            }
            for &v in &pi {
                if pt_in_tri_strict(v, pj[0], pj[1], pj[2]) {
                    return true;
                }
            }
            for &v in &pj {
                if pt_in_tri_strict(v, pi[0], pi[1], pi[2]) {
                    return true;
                }
            }
        }
    }
    false
}

/// Count non-degenerate 3D triangles that have inverted or collapsed 2D UV area.
pub(crate) fn count_bad_uv_tris(
    mesh: &PolyMesh,
    faces: &[usize],
    face_local_verts: &[Vec<usize>],
    uvs: &[[f64; 2]],
    area_3d: f64,
) -> (usize, f64) {
    let mut uv_area_abs = 0.0f64;
    for (idx, &fi) in faces.iter().enumerate() {
        let lv = &face_local_verts[idx];
        for [ca, cb, cc] in mesh.triangulate_face_corners(fi) {
            let (a, b, c) = (lv[ca], lv[cb], lv[cc]);
            uv_area_abs += 0.5
                * ((uvs[b][0] - uvs[a][0]) * (uvs[c][1] - uvs[a][1])
                    - (uvs[c][0] - uvs[a][0]) * (uvs[b][1] - uvs[a][1]))
                    .abs();
        }
    }
    let scale_sq = if uv_area_abs > 1e-18 && area_3d > 1e-18 {
        area_3d / uv_area_abs
    } else {
        1.0
    };
    let mut bad = 0usize;
    for (idx, &fi) in faces.iter().enumerate() {
        let lv = &face_local_verts[idx];
        let fv = &mesh.faces[fi].verts;
        for [ca, cb, cc] in mesh.triangulate_face_corners(fi) {
            let va = mesh.verts[fv[ca]];
            let vb = mesh.verts[fv[cb]];
            let vc = mesh.verts[fv[cc]];
            let a3 = 0.5 * (vb - va).cross(vc - va).len();
            let (a, b, c) = (lv[ca], lv[cb], lv[cc]);
            let sa = 0.5
                * ((uvs[b][0] - uvs[a][0]) * (uvs[c][1] - uvs[a][1])
                    - (uvs[c][0] - uvs[a][0]) * (uvs[b][1] - uvs[a][1]))
                * scale_sq;
            if a3 <= 1e-12 {
                if !sa.is_finite() || sa < -1e-12 {
                    bad += 1;
                }
                continue;
            }
            if !sa.is_finite() || sa <= 1e-6 * a3 {
                bad += 1;
            }
        }
    }
    (bad, uv_area_abs)
}

/// Blender `p_chart_fill_holes` analogue: detect internal boundary loops (all
/// boundary cycles strictly shorter than the longest outer boundary loop) and
/// synthesize a temporary centroid vertex + reverse-wound fan triangles so
/// LSCM/ABF++ solve across enclosed holes without inward pinching.
pub(crate) fn collect_inner_hole_fill_tris(
    n_verts: usize,
    tris: &[[usize; 3]],
    pos_of: &dyn Fn(usize) -> Vec3,
) -> (Vec<[usize; 3]>, Vec<Vec3>) {
    let mut directed: BTreeSet<(usize, usize)> = BTreeSet::new();
    for &[a, b, c] in tris {
        directed.insert((a, b));
        directed.insert((b, c));
        directed.insert((c, a));
    }
    let mut next_map: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for &(a, b) in &directed {
        if !directed.contains(&(b, a)) {
            next_map.entry(a).or_default().push(b);
        }
    }
    let mut cycles: Vec<(Vec<usize>, f64)> = Vec::new();
    while let Some((&start, _)) = next_map.iter().find(|(_, vs)| !vs.is_empty()) {
        let mut cyc = Vec::new();
        let mut cur = start;
        let mut perim = 0.0f64;
        for _ in 0..(n_verts + 4) {
            cyc.push(cur);
            let next = match next_map.get_mut(&cur) {
                Some(vs) if !vs.is_empty() => vs.remove(0),
                _ => break,
            };
            perim += (pos_of(next) - pos_of(cur)).len();
            cur = next;
            if cur == start {
                break;
            }
        }
        if cur == start && cyc.len() >= 3 {
            cycles.push((cyc, perim));
        }
    }
    if cycles.len() <= 1 {
        return (Vec::new(), Vec::new());
    }
    let outer_idx = (0..cycles.len())
        .max_by(|&a, &b| cycles[a].1.total_cmp(&cycles[b].1))
        .unwrap_or(0);
    let mut extra_tris = Vec::new();
    let mut extra_verts = Vec::new();
    for (ci, (cyc, _)) in cycles.into_iter().enumerate() {
        if ci == outer_idx {
            continue;
        }
        let m = cyc.len();
        let mut cen = Vec3::ZERO;
        for &v in &cyc {
            cen += pos_of(v);
        }
        cen = cen * (1.0 / (m as f64));
        let cv = n_verts + extra_verts.len();
        extra_verts.push(cen);
        for k in 0..m {
            let a = cyc[k];
            let b = cyc[(k + 1) % m];
            extra_tris.push([b, a, cv]);
        }
    }
    (extra_tris, extra_verts)
}

/// Compute Level-1 OpenSubdiv limit-surface vertex positions (`0..mesh.verts.len()`)
/// matching Blender `UnwrapOptions::use_subsurf_data`: callers unwrap on the
/// smoothed subsurf contours and restore `mesh.verts` afterward while keeping the
/// exact original face/corner topology.
pub(crate) fn subsurf_contour_positions(mesh: &PolyMesh) -> Vec<Vec3> {
    let sub = crate::core::model::ops::subsurf_catmull_clark_ex(mesh, 1, None, true, 1);
    sub.verts[..mesh.verts.len()].to_vec()
}

/// Recompute UV stats for `mesh` after restoring original vertex positions from
/// a `use_subsurf_data` proxy unwrap.
pub(crate) fn recompute_uv_stats(mesh: &PolyMesh, charts: usize) -> UvStats {
    let mut total_uv_area = 0.0f64;
    let mut stretch_sum = 0.0f64;
    let mut max_stretch = 1.0f64;
    let mut tri_cnt = 0usize;
    let mut inverted = 0usize;
    let mut density_sum = 0.0f64;
    let mut density_sq_sum = 0.0f64;
    let mut density_w_sum = 0.0f64;
    for fi in 0..mesh.faces.len() {
        let f_uvs = &mesh.faces[fi].uvs;
        if f_uvs.len() != mesh.faces[fi].verts.len() {
            continue;
        }
        for [ca, cb, cc] in mesh.triangulate_face_corners(fi) {
            let (ua, ub, uc) = (f_uvs[ca], f_uvs[cb], f_uvs[cc]);
            let sa = 0.5
                * (((ub[0] - ua[0]) as f64) * ((uc[1] - ua[1]) as f64)
                    - ((uc[0] - ua[0]) as f64) * ((ub[1] - ua[1]) as f64));
            if sa < -1e-10 {
                inverted += 1;
            }
            let uv_a = sa.abs();
            total_uv_area += uv_a;
            let va = mesh.verts[mesh.faces[fi].verts[ca]];
            let vb = mesh.verts[mesh.faces[fi].verts[cb]];
            let vc = mesh.verts[mesh.faces[fi].verts[cc]];
            let a3 = 0.5 * (vb - va).cross(vc - va).len();
            if a3 > 1e-12 && uv_a > 1e-12 {
                let rho = (uv_a / a3).sqrt();
                density_sum += a3 * rho;
                density_sq_sum += a3 * rho * rho;
                density_w_sum += a3;
                let e1_3 = (vb - va).len_sq();
                let e2_3 = (vc - va).len_sq();
                let e3_3 = (vc - vb).len_sq();
                let e1_2 = ((ub[0] - ua[0]) as f64).powi(2) + ((ub[1] - ua[1]) as f64).powi(2);
                let e2_2 = ((uc[0] - ua[0]) as f64).powi(2) + ((uc[1] - ua[1]) as f64).powi(2);
                let e3_2 = ((uc[0] - ub[0]) as f64).powi(2) + ((uc[1] - ub[1]) as f64).powi(2);
                let q3 = (e1_3 + e2_3 + e3_3) / (4.0 * 3.0f64.sqrt() * a3);
                let q2 = (e1_2 + e2_2 + e3_2) / (4.0 * 3.0f64.sqrt() * uv_a);
                let ratio = (q2 / q3.max(1e-9)).max(q3 / q2.max(1e-9)).clamp(1.0, 20.0);
                stretch_sum += ratio;
                max_stretch = max_stretch.max(ratio);
                tri_cnt += 1;
            }
        }
    }
    let texel_cv = if density_w_sum > 1e-12 && density_sum > 1e-12 {
        let mean_rho = density_sum / density_w_sum;
        let var_rho = (density_sq_sum / density_w_sum - mean_rho * mean_rho).max(0.0);
        var_rho.sqrt() / mean_rho
    } else {
        0.0
    };
    UvStats {
        charts,
        utilization: total_uv_area.clamp(0.0, 1.0),
        mean_stretch: if tri_cnt > 0 { stretch_sum / tri_cnt as f64 } else { 1.0 },
        max_stretch,
        inverted_tris: inverted,
        texel_cv,
        non_manifold_edges: count_non_manifold_edges(mesh),
    }
}
