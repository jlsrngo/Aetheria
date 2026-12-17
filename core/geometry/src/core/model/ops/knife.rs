//! Knife cut operator (`geometry::core::model::ops::knife`, parity K18;
//! Blender `editors/mesh/editmesh_knife.cc` algorithm core, reimplemented
//! declaratively): intersect a cut polyline with the mesh surface, sort hits
//! along the path, chain hits per face, and split faces along the chains.
//! Editor interaction (drawing, snapping, ortho lock) is `[C]` and not ported.
//! Polyline vertices lying on the surface count as hits (as do transversal
//! segment crossings); chains with fewer than two boundary points in a face
//! (path endpoints inside a face) do not split that face.

use super::*;

#[derive(Clone, Copy, PartialEq, Debug)]
enum HitKind {
    Vert(usize),
    Insert(usize),
}

struct KnifeHit {
    s: f64,
    face: usize,
    kind: HitKind,
}

/// Segment/triangle intersections (Möller–Trumbore; `d` is the full segment
/// vector). Returns `(t, barycentric)` pairs with `t ∈ [0, 1]`. Coplanar
/// segments (knife strokes lying in a face) return the overlap interval
/// endpoints, clipped in barycentric space.
fn seg_tri_hits(o: Vec3, d: Vec3, a: Vec3, b: Vec3, c: Vec3) -> Vec<(f64, [f64; 3])> {
    let e1 = b - a;
    let e2 = c - a;
    let pvec = d.cross(e2);
    let det = e1.dot(pvec);
    if det.abs() < 1e-15 {
        // Parallel: only coplanar segments intersect.
        let n = e1.cross(e2);
        let nl = n.len();
        if nl < 1e-24 || ((o - a).dot(n) / nl).abs() > 1e-7 {
            return Vec::new();
        }
        let b0 = knife_barycentric(o, a, b, c);
        let b1 = knife_barycentric(o + d, a, b, c);
        let (mut lo, mut hi) = (0.0f64, 1.0f64);
        for i in 0..3 {
            let (w0, dw) = (b0[i], b1[i] - b0[i]);
            if dw.abs() < 1e-15 {
                if w0 < -1e-9 {
                    return Vec::new();
                }
            } else {
                let tc = -w0 / dw;
                if dw > 0.0 {
                    lo = lo.max(tc);
                } else {
                    hi = hi.min(tc);
                }
            }
        }
        if lo > hi + 1e-12 {
            return Vec::new();
        }
        let bary_at = |t: f64| {
            [
                b0[0] + (b1[0] - b0[0]) * t,
                b0[1] + (b1[1] - b0[1]) * t,
                b0[2] + (b1[2] - b0[2]) * t,
            ]
        };
        if (hi - lo).abs() < 1e-12 {
            vec![(lo.clamp(0.0, 1.0), bary_at(lo))]
        } else {
            vec![
                (lo.clamp(0.0, 1.0), bary_at(lo)),
                (hi.clamp(0.0, 1.0), bary_at(hi)),
            ]
        }
    } else {
        let inv = 1.0 / det;
        let tvec = o - a;
        let u = tvec.dot(pvec) * inv;
        if u < -1e-9 || u > 1.0 + 1e-9 {
            return Vec::new();
        }
        let qvec = tvec.cross(e1);
        let v = d.dot(qvec) * inv;
        if v < -1e-9 || u + v > 1.0 + 1e-9 {
            return Vec::new();
        }
        let t = e2.dot(qvec) * inv;
        if t < -1e-12 || t > 1.0 + 1e-12 || !t.is_finite() {
            return Vec::new();
        }
        vec![(t.clamp(0.0, 1.0), [1.0 - u - v, u, v])]
    }
}

fn knife_barycentric(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> [f64; 3] {
    let (v0, v1, v2) = (b - a, c - a, p - a);
    let (d00, d01, d11) = (v0.dot(v0), v0.dot(v1), v1.dot(v1));
    let (d20, d21) = (v2.dot(v0), v2.dot(v1));
    let denom = d00 * d11 - d01 * d01;
    if denom.abs() < 1e-24 {
        return [-1.0, -1.0, -1.0];
    }
    let v = (d11 * d20 - d01 * d21) / denom;
    let w = (d00 * d21 - d01 * d20) / denom;
    [1.0 - v - w, v, w]
}

/// Cuts the mesh along a polyline (kernel parity K18). Returns the mesh
/// unchanged when the polyline does not cross any face with a splittable chain.
pub fn knife_cut(
    mesh: &PolyMesh,
    cut_points: &[Vec3],
    op_id: u32,
) -> Result<PolyMesh, String> {
    if cut_points.len() < 2 {
        return Err("[CHECK] knife_cut needs at least 2 polyline points".into());
    }
    if cut_points.iter().any(|p| !p.is_finite()) {
        return Err("[CHECK] knife_cut points must be finite".into());
    }
    if mesh.faces.is_empty() {
        return Err("knife_cut: empty mesh".into());
    }
    let mut out_verts: Vec<Vec3> = mesh.verts.clone();
    // Cumulative arc length at each polyline point.
    let mut cum = vec![0.0f64; cut_points.len()];
    for i in 1..cut_points.len() {
        cum[i] = cum[i - 1] + (cut_points[i] - cut_points[i - 1]).len();
    }

    // Insert registries (dedupe by identity).
    let mut edge_inserts: BTreeMap<(usize, usize), Vec<(f64, usize)>> = BTreeMap::new();
    let mut interior_inserts: BTreeMap<(i64, i64, i64), usize> = BTreeMap::new();
    let mut interior_uv: BTreeMap<usize, [f32; 2]> = BTreeMap::new();

    let classify = |out_verts: &mut Vec<Vec3>,
                    edge_inserts: &mut BTreeMap<(usize, usize), Vec<(f64, usize)>>,
                    interior_inserts: &mut BTreeMap<(i64, i64, i64), usize>,
                    interior_uv: &mut BTreeMap<usize, [f32; 2]>,
                    face: &Face,
                    tri: [usize; 3],
                    bary: [f64; 3],
                    t_seg: f64,
                    point: Vec3|
     -> Option<HitKind> {
        let eps = 1e-9;
        let argmax = (0..3).max_by(|&x, &y| bary[x].total_cmp(&bary[y])).unwrap_or(0);
        if bary[argmax] > 1.0 - eps {
            return Some(HitKind::Vert(tri[argmax]));
        }
        let m_poly = face.verts.len();
        let is_face_edge = |a: usize, b: usize| -> bool {
            (0..m_poly).any(|idx| {
                let u = face.verts[idx];
                let v = face.verts[(idx + 1) % m_poly];
                (u == a && v == b) || (u == b && v == a)
            })
        };
        for i in 0..3 {
            if bary[i].abs() < eps {
                let (x, y) = (tri[(i + 1) % 3], tri[(i + 2) % 3]);
                if is_face_edge(x, y) {
                    let (lo, hi) = if x < y { (x, y) } else { (y, x) };
                    let t_hi = if hi == x { bary[(i + 1) % 3] } else { bary[(i + 2) % 3] };
                    let t_from_lo = t_hi.clamp(0.0, 1.0);
                    let list = edge_inserts.entry((lo, hi)).or_default();
                    if let Some(&(_, idx)) = list.iter().find(|&&(t, _)| (t - t_from_lo).abs() < 1e-9) {
                        return Some(HitKind::Insert(idx));
                    }
                    let idx = out_verts.len();
                    out_verts.push(point);
                    list.push((t_from_lo, idx));
                    return Some(HitKind::Insert(idx));
                } else if t_seg > 1e-9 && t_seg < 1.0 - 1e-9 {
                    // Internal triangulation diagonal crossed strictly in the middle of a
                    // straight cut segment: skip adding a redundant collinear vertex.
                    return None;
                }
            }
        }
        let key = (
            (point.x * 1e7).round() as i64,
            (point.y * 1e7).round() as i64,
            (point.z * 1e7).round() as i64,
        );
        if let Some(&idx) = interior_inserts.get(&key) {
            return Some(HitKind::Insert(idx));
        }
        let idx = out_verts.len();
        out_verts.push(point);
        interior_inserts.insert(key, idx);
        if face.uvs.len() == face.verts.len() && face.verts.len() >= 3 {
            let uv_of = |v: usize| -> Option<[f32; 2]> {
                face.verts.iter().position(|&x| x == v).map(|i| face.uvs[i])
            };
            if let (Some(u0), Some(u1), Some(u2)) = (uv_of(tri[0]), uv_of(tri[1]), uv_of(tri[2])) {
                interior_uv.insert(
                    idx,
                    [
                        (bary[0] * u0[0] as f64 + bary[1] * u1[0] as f64 + bary[2] * u2[0] as f64) as f32,
                        (bary[0] * u0[1] as f64 + bary[1] * u1[1] as f64 + bary[2] * u2[1] as f64) as f32,
                    ],
                );
            }
        }
        Some(HitKind::Insert(idx))
    };

    let mut hits: Vec<KnifeHit> = Vec::new();
    // Transversal segment crossings.
    for seg in 0..cut_points.len() - 1 {
        let (o, q) = (cut_points[seg], cut_points[seg + 1]);
        let d = q - o;
        let seg_len = d.len();
        if seg_len < 1e-15 {
            continue;
        }
        for (fi, face) in mesh.faces.iter().enumerate() {
            let m = face.verts.len();
            if m < 3 {
                continue;
            }
            // Audit A22: tessellate with the kernel ear-clipping
            // triangulation instead of a verts[0] fan, which covers area
            // outside concave faces (bogus hits in the notch region).
            for tri in mesh.triangulate_face(fi) {
                let (a, b, c) = (
                    mesh.verts[tri[0]],
                    mesh.verts[tri[1]],
                    mesh.verts[tri[2]],
                );
                for (t, bary) in seg_tri_hits(o, d, a, b, c) {
                    let point = o + d * t;
                    if let Some(kind) = classify(
                        &mut out_verts,
                        &mut edge_inserts,
                        &mut interior_inserts,
                        &mut interior_uv,
                        face,
                        tri,
                        bary,
                        t,
                        point,
                    ) {
                        hits.push(KnifeHit {
                            s: cum[seg] + t * seg_len,
                            face: fi,
                            kind,
                        });
                    }
                }
            }
        }
    }
    // Polyline vertices on the surface are already covered as segment
    // endpoints (t=0/1) by the crossings above; no separate joint pass.
    if hits.is_empty() {
        return Ok(mesh.clone());
    }
    hits.sort_by(|x, y| x.s.total_cmp(&y.s).then_with(|| x.face.cmp(&y.face)));
    // Dedupe identical (point, face) hits (fan-triangle duplicates), but keep
    // the same point attributed to several faces (shared edges/vertices) so
    // each face's chain can use it as a boundary point.
    hits.dedup_by(|a, b| a.kind == b.kind && a.face == b.face);

    // Group hits into per-face chains: within one face, hits are consecutive
    // along the path unless another face's hit lies strictly between them in
    // arc length (shared-edge/vertex points, present in several faces at the
    // same s, do not break a chain).
    struct Chain {
        face: usize,
        pts: Vec<usize>,
        s_start: f64,
    }
    let point_idx = |kind: HitKind| -> usize {
        match kind {
            HitKind::Vert(v) => v,
            HitKind::Insert(i) => i,
        }
    };
    let mut all_s: Vec<f64> = hits.iter().map(|h| h.s).collect();
    all_s.sort_by(|a, b| a.total_cmp(b));
    all_s.dedup_by(|a, b| (*a - *b).abs() < 1e-12);
    let has_between = |lo: f64, hi: f64| -> bool {
        all_s.iter().any(|&s| s > lo + 1e-12 && s < hi - 1e-12)
    };
    let mut chains: Vec<Chain> = Vec::new();
    for fi in 0..mesh.faces.len() {
        let fhits: Vec<&KnifeHit> = hits.iter().filter(|h| h.face == fi).collect();
        let mut cur_pts: Vec<usize> = Vec::new();
        let mut cur_s = 0.0f64;
        let mut prev_s: Option<f64> = None;
        for h in fhits {
            let pt = point_idx(h.kind);
            let breaks = match prev_s {
                Some(ps) => has_between(ps, h.s),
                None => false,
            };
            if breaks && !cur_pts.is_empty() {
                chains.push(Chain {
                    face: fi,
                    pts: std::mem::take(&mut cur_pts),
                    s_start: cur_s,
                });
                cur_s = h.s;
            }
            if cur_pts.is_empty() {
                cur_s = h.s;
            }
            if cur_pts.last() != Some(&pt) {
                cur_pts.push(pt);
            }
            prev_s = Some(h.s);
        }
        if !cur_pts.is_empty() {
            chains.push(Chain {
                face: fi,
                pts: cur_pts,
                s_start: cur_s,
            });
        }
    }
    chains.sort_by(|a, b| a.s_start.total_cmp(&b.s_start).then_with(|| a.face.cmp(&b.face)));

    // Expanded face loops with edge inserts (and per-face UVs for inserts).
    let mut loops: Vec<(usize, Vec<usize>)> = Vec::with_capacity(mesh.faces.len());
    let mut face_uv: Vec<BTreeMap<usize, [f32; 2]>> = Vec::with_capacity(mesh.faces.len());
    for (fi, face) in mesh.faces.iter().enumerate() {
        let mut uv_map = op_uv_map(face);
        let m = face.verts.len();
        let mut ring: Vec<usize> = Vec::new();
        for i in 0..m {
            let a = face.verts[i];
            let b = face.verts[(i + 1) % m];
            ring.push(a);
            let key = if a < b { (a, b) } else { (b, a) };
            if let Some(list) = edge_inserts.get(&key) {
                let mut along: Vec<(f64, usize)> = list
                    .iter()
                    .map(|&(tlo, idx)| {
                        let t = if a == key.0 { tlo } else { 1.0 - tlo };
                        (t, idx)
                    })
                    .collect();
                along.sort_by(|x, y| x.0.total_cmp(&y.0));
                for &(t, idx) in &along {
                    ring.push(idx);
                    if let (Some(&ua), Some(&ub)) = (uv_map.get(&a), uv_map.get(&b)) {
                        uv_map.insert(
                            idx,
                            [
                                (ua[0] as f64 * (1.0 - t) + ub[0] as f64 * t) as f32,
                                (ua[1] as f64 * (1.0 - t) + ub[1] as f64 * t) as f32,
                            ],
                        );
                    }
                }
            }
        }
        for (&pt, uv) in &interior_uv {
            if ring.contains(&pt) {
                uv_map.insert(pt, *uv);
            }
        }
        face_uv.push(uv_map);
        loops.push((fi, ring));
    }

    // Split faces along chains, in path order.
    for chain in &chains {
        if chain.pts.len() < 2 {
            continue;
        }
        // Find the loop holding this chain: at least two chain points on the
        // ring, and every other chain point must be an insert (interior or
        // fan-diagonal points legitimately float off the ring).
        let insert_set: BTreeSet<usize> = edge_inserts
            .values()
            .flat_map(|list| list.iter().map(|&(_, idx)| idx))
            .chain(interior_inserts.values().copied())
            .collect();
        // Prefer the chain's own face loop; an interior-ending chain has a
        // single ring point, so accept in_ring>=1 there (audit B5), while
        // the generic fallback still requires >=2 ring points.
        let loop_ok = |src: usize, ring: &[usize], min_in_ring: usize| -> bool {
            let in_ring = chain.pts.iter().filter(|pt| ring.contains(pt)).count();
            in_ring >= min_in_ring
                && chain
                    .pts
                    .iter()
                    .all(|pt| ring.contains(pt) || insert_set.contains(pt))
                && (src == chain.face || min_in_ring >= 2)
        };
        let Some(li) = loops
            .iter()
            .position(|(src, ring)| loop_ok(*src, ring, 2))
            .or_else(|| loops.iter().position(|(src, ring)| loop_ok(*src, ring, 1)))
            .or_else(|| loops.iter().position(|(src, ring)| loop_ok(*src, ring, 0)))
            .or_else(|| {
                loops.iter().position(|(_, ring)| {
                    let in_ring = chain.pts.iter().filter(|pt| ring.contains(pt)).count();
                    in_ring >= 2
                        && chain
                            .pts
                            .iter()
                            .all(|pt| ring.contains(pt) || insert_set.contains(pt))
                })
            })
        else {
            continue;
        };
        let (src_face, ring) = loops[li].clone();
        let _ = src_face;
        // Boundary points of this chain present in the ring, in chain order.
        let mut boundary: Vec<(usize, usize)> = Vec::new(); // (ring_pos, pt)
        for &pt in &chain.pts {
            if let Some(pos) = ring.iter().position(|&x| x == pt) {
                boundary.push((pos, pt));
            }
        }
        let mut seq: Vec<usize> = chain.pts.clone();
        if boundary.len() < 2 {
            // Audit B5: the cut ends inside this face. Connect each
            // interior end to the nearest ring vertex (Blender knife
            // behavior for a cut terminating in a face), turning the
            // chain into a splittable boundary-to-boundary path. The
            // distinctness check below rejects degenerate extensions.
            let nearest_ring_vertex = |pt: usize, seq: &[usize]| -> Option<usize> {
                let p = out_verts[pt];
                ring.iter()
                    .copied()
                    .filter(|v| !seq.contains(v))
                    .min_by(|&a, &b| {
                        (out_verts[a] - p)
                            .len_sq()
                            .total_cmp(&(out_verts[b] - p).len_sq())
                    })
            };
            if !ring.contains(&seq[0]) {
                match nearest_ring_vertex(seq[0], &seq) {
                    Some(v) => seq.insert(0, v),
                    None => continue,
                }
            }
            if !seq.last().map(|v| ring.contains(v)).unwrap_or(false) {
                match nearest_ring_vertex(*seq.last().unwrap(), &seq) {
                    Some(v) => seq.push(v),
                    None => continue,
                }
            }
            boundary.clear();
            for &pt in &seq {
                if let Some(pos) = ring.iter().position(|&x| x == pt) {
                    boundary.push((pos, pt));
                }
            }
            if boundary.len() < 2 {
                continue;
            }
        }
        // Orient the chain so its boundary points ascend in ring position.
        let ascending = boundary.windows(2).all(|w| w[0].0 < w[1].0);
        let descending = boundary.windows(2).all(|w| w[0].0 > w[1].0);
        if descending {
            seq.reverse();
        } else if !ascending {
            continue;
        }
        let first_pos = boundary.first().unwrap().0.min(boundary.last().unwrap().0);
        let last_pos = boundary.first().unwrap().0.max(boundary.last().unwrap().0);
        let m = ring.len();
        let arc_between = |from: usize, to: usize, ring: &[usize]| -> Vec<usize> {
            let mut outv = Vec::new();
            let mut i = from;
            while i != to {
                i = (i + 1) % ring.len();
                if i != to {
                    outv.push(ring[i]);
                }
            }
            outv
        };
        let mut p1 = seq.clone();
        p1.extend(arc_between(last_pos, first_pos, &ring));
        let mut p2: Vec<usize> = seq.iter().rev().copied().collect();
        p2.extend(arc_between(first_pos, last_pos, &ring));
        let distinct = |v: &[usize]| -> bool {
            let mut s = BTreeSet::new();
            v.iter().all(|x| s.insert(*x))
        };
        if p1.len() < 3 || p2.len() < 3 || !distinct(&p1) || !distinct(&p2) {
            continue;
        }
        let _ = m;
        loops[li].1 = p1;
        loops.push((src_face, p2));
    }

    let mut out = mesh.clone();
    out.verts = out_verts;
    out.uv_layers.clear();
    out.sharp_faces.clear();
    out.named_attributes.clear();
    out.sculpt_mask.clear();
    out.vertex_creases.clear();
    let mut new_faces: Vec<Face> = Vec::with_capacity(loops.len());
    let mut out_uv_layers: BTreeMap<String, Vec<Vec<[f32; 2]>>> = mesh
        .uv_layers
        .keys()
        .map(|k| (k.clone(), Vec::with_capacity(loops.len())))
        .collect();
    for (src, ring) in &loops {
        let template = &mesh.faces[*src];
        let mut nf = op_make_face(
            template,
            ring.iter().copied().collect(),
            op_id,
            &face_uv[*src],
        );
        nf.face_set = template.face_set;
        let dst_fi = new_faces.len();
        if mesh.sharp_faces.contains(src) {
            out.sharp_faces.insert(dst_fi);
        }
        for (lname, out_rows) in &mut out_uv_layers {
            out_rows.push(
                mesh.uv_layers
                    .get(lname)
                    .and_then(|l| l.get(*src))
                    .cloned()
                    .unwrap_or_default(),
            );
        }
        new_faces.push(nf);
    }
    out.faces = new_faces;
    out.uv_layers = out_uv_layers;
    // Propagate edge marks onto split edge chains from `edge_inserts`.
    for (key, inserts) in &edge_inserts {
        if inserts.is_empty() {
            continue;
        }
        let mut sorted = inserts.clone();
        sorted.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut seq = Vec::with_capacity(sorted.len() + 2);
        seq.push(key.0);
        for &(_, idx) in &sorted {
            seq.push(idx);
        }
        seq.push(key.1);
        if out.sharp_edges.remove(key) {
            for w in seq.windows(2) {
                out.sharp_edges.insert(edge_key(w[0], w[1]));
            }
        }
        if out.uv_seams.remove(key) {
            for w in seq.windows(2) {
                out.uv_seams.insert(edge_key(w[0], w[1]));
            }
        }
        if let Some(w_val) = out.edge_creases.remove(key) {
            for w in seq.windows(2) {
                out.set_edge_crease(w[0], w[1], w_val);
            }
        }
    }
    // Barycentrically transfer per-corner colors, corner_normals, multi-UV layers,
    // sculpt_mask, vertex_creases, and named_attributes onto the new cut rings/vertices.
    let mut need_transfer = !mesh.uv_layers.is_empty()
        || !mesh.color_layers.is_empty()
        || !mesh.sculpt_mask.is_empty()
        || !mesh.vertex_creases.is_empty()
        || !mesh.named_attributes.is_empty()
        || mesh.faces.iter().any(|f| !f.colors.is_empty() || !f.corner_normals.is_empty());
    if need_transfer {
        let saved_uvs: Vec<Vec<[f32; 2]>> = out.faces.iter().map(|f| f.uvs.clone()).collect();
        let saved_sharp = out.sharp_edges.clone();
        let saved_seams = out.uv_seams.clone();
        let saved_creases = out.edge_creases.clone();
        out.transfer_attributes_nearest_barycentric(mesh);
        for (fi, f) in out.faces.iter_mut().enumerate() {
            if !saved_uvs[fi].is_empty() {
                f.uvs = saved_uvs[fi].clone();
            }
        }
        out.sharp_edges = saved_sharp;
        out.uv_seams = saved_seams;
        out.edge_creases = saved_creases;
    }
    need_transfer = false;
    let _ = need_transfer;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knife_cut_concave_face_notch_is_not_hit() {
        // Audit A22: raycast tessellation used a verts[0] fan, which
        // covers the notch of a concave face — a cut through the notch
        // (outside the polygon) inserted a bogus interior vertex there.
        // Kernel ear-clipping triangulation must drive hit testing.
        let mut m = PolyMesh::new();
        for v in [
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(2.0, 1.0, 0.0),
            Vec3::new(0.0, 2.0, 0.0),
            Vec3::new(1.0, 1.0, 0.0),
        ] {
            m.add_vert(v);
        }
        m.add_face(smallvec::smallvec![0, 1, 2, 3], 1, None);
        // Endpoint (0.2, 1.5) lies inside the verts[0]-fan triangle
        // (0,0),(0,2),(1,1) but outside the dart polygon (scanline
        // y=1.5 interior is x in [0.5, 1]). Fan raycast inserts a bogus
        // interior vertex there; ear-clip tessellation must not.
        let end = Vec3::new(0.2, 1.5, 0.0);
        let out = knife_cut(&m, &[Vec3::new(0.2, -1.0, 0.0), end], 7).unwrap();
        assert!(
            !out.verts
                .iter()
                .any(|v| (v.x - end.x).abs() < 1e-9 && (v.y - end.y).abs() < 1e-9),
            "notch endpoint {end:?} is outside the dart and must not be inserted"
        );
    }

    #[test]
    fn knife_cut_diagonal_across_top_face() {
        let base = crate::core::primitives::make_box(2.0, 2.0, 2.0, 1);
        let before = base.faces.len();
        let out = knife_cut(
            &base,
            &[Vec3::new(-3.0, -3.0, 1.0), Vec3::new(3.0, 3.0, 1.0)],
            7,
        )
        .unwrap();
        assert_eq!(out.faces.len(), before + 1, "top face split into two");
        let inv = crate::invariants::MeshInvariants::compute(&out);
        assert!(inv.watertight && inv.consistent_winding, "knife result stays manifold: {inv:?}");
    }

    #[test]
    fn knife_cut_bends_over_edge_on_surface() {
        let base = crate::core::primitives::make_box(2.0, 2.0, 2.0, 1);
        // Surface path: top edge midpoint -> top face interior -> top/+X edge
        // midpoint -> down the +X face to its bottom edge midpoint.
        let pts = [
            Vec3::new(-1.0, 0.0, 1.0),
            Vec3::new(0.0, 0.0, 1.0),
            Vec3::new(1.0, 0.0, 1.0),
            Vec3::new(1.0, 0.0, -1.0),
        ];
        let out = knife_cut(&base, &pts, 7).unwrap();
        assert_eq!(out.faces.len(), base.faces.len() + 2, "top and +X faces split");
        let inv = crate::invariants::MeshInvariants::compute(&out);
        assert!(inv.watertight && inv.consistent_winding, "manifold preserved: {inv:?}");
        // New vertices were inserted on the cut path.
        assert!(out.verts.len() > base.verts.len());
    }

    #[test]
    fn knife_cut_no_hit_and_errors() {
        let base = crate::core::primitives::make_box(2.0, 2.0, 2.0, 1);
        let miss = knife_cut(
            &base,
            &[Vec3::new(-3.0, 5.0, 5.0), Vec3::new(3.0, 5.0, 5.0)],
            7,
        )
        .unwrap();
        assert_eq!(miss.faces.len(), base.faces.len());
        assert_eq!(miss.verts.len(), base.verts.len());
        assert!(knife_cut(&base, &[Vec3::ZERO], 7).is_err());
        assert!(knife_cut(
            &base,
            &[Vec3::ZERO, Vec3::new(f64::NAN, 0.0, 0.0)],
            7
        )
        .is_err());
    }

    #[test]
    fn knife_cut_ending_in_face_interior_splits_face() {
        // Audit B5: segment enters the top face through its -X edge and
        // terminates in the face interior. The cut must connect to the
        // nearest ring vertex and split the top face (before+1 faces),
        // staying watertight — previously the face was left unsplit.
        let base = crate::core::primitives::make_box(2.0, 2.0, 2.0, 1);
        let before = base.faces.len();
        let out = knife_cut(
            &base,
            &[Vec3::new(-3.0, 0.0, 1.0), Vec3::new(0.0, 0.0, 1.0)],
            7,
        )
        .unwrap();
        assert_eq!(out.faces.len(), before + 1, "top face split by interior-ending cut");
        let inv = crate::invariants::MeshInvariants::compute(&out);
        assert!(inv.watertight && inv.consistent_winding, "manifold preserved: {inv:?}");
        // The interior endpoint vertex exists on the top plane.
        assert!(out.verts.iter().any(|v| (*v - Vec3::new(0.0, 0.0, 1.0)).len() < 1e-9));
    }

    #[test]
    fn knife_cut_preserves_layers_seams_and_named_attributes() {
        use crate::core::model::attributes::{AttributeDomain, AttributeStorage, NamedAttribute};
        let mut base = crate::core::primitives::make_box_ex(2.0, 2.0, 2.0, true, 1).unwrap();
        let top_fi = base
            .faces
            .iter()
            .position(|f| f.has_tag("top"))
            .unwrap();
        let rows: Vec<Vec<[f32; 2]>> = base.faces.iter().map(|f| f.uvs.clone()).collect();
        base.uv_layers.insert("DetailUV".to_string(), rows);
        base.mark_sharp_faces(&[top_fi]);
        let va = base.faces[top_fi].verts[0];
        let vb = base.faces[top_fi].verts[1];
        base.mark_uv_seams(&[(va, vb)]);
        base.set_named_attribute(NamedAttribute::new(
            "z_val",
            AttributeDomain::Point,
            AttributeStorage::Float(base.verts.iter().map(|v| v.z).collect()),
        ))
        .unwrap();
        let out = knife_cut(
            &base,
            &[Vec3::new(-3.0, -3.0, 1.0), Vec3::new(3.0, 3.0, 1.0)],
            7,
        )
        .unwrap();
        assert_eq!(out.uv_layers["DetailUV"].len(), out.faces.len());
        assert_eq!(out.sharp_faces.len(), 2, "split top sharp face produces 2 sharp faces");
        assert!(out.uv_seams.contains(&edge_key(va, vb)));
        assert!(out.named_attributes.get("z_val").is_some());
    }
}
