//! Chart segmentation (dihedral seams, concave split, boundary checks).
use crate::math::Vec3;
use crate::mesh::{edge_key, PolyMesh};
use std::collections::{HashMap, HashSet, VecDeque};

use super::types::UvMeshPrep;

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
        let mut mean_c = Vec3::ZERO;
        for &fi in &chart {
            mean_c += prep.face_c[fi];
        }
        mean_c = mean_c / (chart.len() as f64);
        let mut left = Vec::new();
        let mut right = Vec::new();
        for fi in chart {
            if prep.face_c[fi].x <= mean_c.x {
                left.push(fi);
            } else {
                right.push(fi);
            }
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
