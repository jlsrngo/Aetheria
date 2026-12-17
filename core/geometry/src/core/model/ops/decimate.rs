//! Mesh operator: decimate (`geometry::core::model::ops::decimate`, parity G41 split).

use super::*;

/// Topology-preserving Quadric Error Metric (QEM) mesh decimation with Edelsbrunner Link-Condition.
/// Reduces face count toward `target_ratio` (in `(0.0..=1.0]`, same floor as
/// the modifier-stack decimate path) or `target_faces` while keeping
/// watertight manifold solids watertight (`NM=0`) and preventing normal flips.
pub fn decimate_mesh(
    mesh: &PolyMesh,
    target_ratio: f64,
    target_faces: Option<usize>,
    op_id: u32,
) -> Result<PolyMesh, String> {
    use std::cmp::Ordering;
    use std::collections::{BinaryHeap, HashSet};

    if mesh.faces.is_empty() || mesh.verts.is_empty() {
        return Err("decimate: empty mesh".into());
    }
    if !target_ratio.is_finite() || target_ratio <= 0.0 {
        return Err(format!("decimate: ratio must be finite and > 0 (got {target_ratio})"));
    }
    let ratio = target_ratio.clamp(0.0, 1.0);
    // Corner-domain attributes per triangle (audit A15: preserve UV seam splits,
    // corner colors, corner normals, and multi-UV layers without averaging across seams).
    let nv0 = mesh.verts.len();
    let layer_names: Vec<String> = mesh.uv_layers.keys().cloned().collect();
    let color_names: Vec<String> = mesh.color_layers.keys().cloned().collect();
    let has_any_uv = mesh.faces.iter().any(|f| f.uvs.len() == f.verts.len() && !f.uvs.is_empty());
    let has_any_col = mesh.faces.iter().any(|f| f.colors.len() == f.verts.len() && !f.colors.is_empty());
    let has_any_cn = mesh.faces.iter().any(|f| f.corner_normals.len() == f.verts.len() && !f.corner_normals.is_empty());
    let has_layer: Vec<bool> = layer_names
        .iter()
        .map(|name| {
            mesh.uv_layers
                .get(name)
                .is_some_and(|l| l.len() == mesh.faces.len() && !l.is_empty())
        })
        .collect();
    let has_color_layer: Vec<bool> = color_names
        .iter()
        .map(|name| {
            mesh.color_layers
                .get(name)
                .is_some_and(|l| l.len() == mesh.faces.len() && !l.is_empty())
        })
        .collect();
    let vert_normals_in: Vec<Vec3> = if mesh.vertex_normals.len() == nv0 {
        mesh.vertex_normals.clone()
    } else {
        Vec::new()
    };
    let skin_in: Vec<crate::core::mesh::SkinVertex> =
        if mesh.skin_vertices.len() == nv0 {
            mesh.skin_vertices.clone()
        } else {
            Vec::new()
        };
    let mut vert_normals_work = vert_normals_in.clone();
    let mut skin_work = skin_in.clone();
    let mut mask_work: Vec<f32> = if mesh.sculpt_mask.len() == nv0 {
        mesh.sculpt_mask.clone()
    } else {
        Vec::new()
    };
    let mut vcrease_work: Vec<f32> = if mesh.vertex_creases.is_empty() {
        Vec::new()
    } else {
        (0..nv0).map(|vi| mesh.vertex_crease(vi)).collect()
    };

    // Triangulate into working mesh with exact per-triangle corner attributes
    let mut verts: Vec<Vec3> = mesh.verts.clone();
    let mut tris: Vec<([usize; 3], u16, SmallVec<[String; 2]>)> = Vec::new();
    let mut tri_uvs: Vec<Option<[[f32; 2]; 3]>> = Vec::new();
    let mut tri_cols: Vec<Option<[[f32; 4]; 3]>> = Vec::new();
    let mut tri_cns: Vec<Option<[Vec3; 3]>> = Vec::new();
    let mut tri_layers: Vec<Vec<Option<[[f32; 2]; 3]>>> = vec![Vec::new(); layer_names.len()];
    let mut tri_color_layers: Vec<Vec<Option<[[f32; 4]; 3]>>> = vec![Vec::new(); color_names.len()];
    let mut tri_face_set: Vec<u32> = Vec::new();
    let mut tri_sharp_face: Vec<bool> = Vec::new();
    for (fi, f) in mesh.faces.iter().enumerate() {
        let arity = f.verts.len();
        let f_uv_ok = f.uvs.len() == arity && !f.uvs.is_empty();
        let f_col_ok = f.colors.len() == arity && !f.colors.is_empty();
        let f_cn_ok = f.corner_normals.len() == arity && !f.corner_normals.is_empty();
        let f_sharp = mesh.sharp_faces.contains(&fi);
        for [ca, cb, cc] in mesh.triangulate_face_corners(fi) {
            let tri = [f.verts[ca], f.verts[cb], f.verts[cc]];
            if tri[0] != tri[1] && tri[1] != tri[2] && tri[2] != tri[0] {
                tris.push((tri, f.mat_id, f.tags.clone()));
                tri_uvs.push(f_uv_ok.then(|| [f.uvs[ca], f.uvs[cb], f.uvs[cc]]));
                tri_cols.push(f_col_ok.then(|| [f.colors[ca], f.colors[cb], f.colors[cc]]));
                tri_cns.push(f_cn_ok.then(|| [f.corner_normals[ca], f.corner_normals[cb], f.corner_normals[cc]]));
                tri_face_set.push(f.face_set);
                tri_sharp_face.push(f_sharp);
                for (li, name) in layer_names.iter().enumerate() {
                    let row_opt = if has_layer[li] {
                        mesh.uv_layers
                            .get(name)
                            .and_then(|l| l.get(fi))
                            .filter(|row| row.len() == arity)
                            .map(|row| [row[ca], row[cb], row[cc]])
                    } else {
                        None
                    };
                    tri_layers[li].push(row_opt);
                }
                for (ci, name) in color_names.iter().enumerate() {
                    let row_opt = if has_color_layer[ci] {
                        mesh.color_layers
                            .get(name)
                            .and_then(|l| l.get(fi))
                            .filter(|row| row.len() == arity)
                            .map(|row| [row[ca], row[cb], row[cc]])
                    } else {
                        None
                    };
                    tri_color_layers[ci].push(row_opt);
                }
            }
        }
    }
    let orig_tris = tris.len();
    let goal = target_faces
        .map(|tf| tf.max(4))
        .unwrap_or_else(|| ((orig_tris as f64) * ratio).round().max(4.0) as usize);
    // Audit A15 residual: Blender errors when asked to decimate a
    // mesh below 4 triangles; previously this returned Ok(clone).
    let reduction_requested = target_faces.map_or(ratio < 1.0, |tf| tf < orig_tris);
    if orig_tris < 4 && reduction_requested {
        return Err(format!(
            "[CHECK] decimate: mesh has only {orig_tris} triangles; decimation requires at least 4"
        ));
    }
    if orig_tris <= goal {
        return Ok(mesh.clone());
    }

    // Per-vertex 4x4 symmetric Quadric Error Matrix stored as 10 upper-triangular floats
    #[derive(Clone, Copy, Default)]
    struct Quadric([f64; 10]);
    impl Quadric {
        #[inline]
        fn from_plane(a: f64, b: f64, c: f64, d: f64) -> Self {
            Self([
                a * a, a * b, a * c, a * d,
                b * b, b * c, b * d,
                c * c, c * d,
                d * d,
            ])
        }
        #[inline]
        fn add_assign(&mut self, o: &Quadric) {
            for i in 0..10 { self.0[i] += o.0[i]; }
        }
        #[inline]
        fn add(&self, o: &Quadric) -> Quadric {
            let mut r = Quadric::default();
            for i in 0..10 { r.0[i] = self.0[i] + o.0[i]; }
            r
        }
        #[inline]
        fn eval(&self, p: Vec3) -> f64 {
            let (x, y, z) = (p.x, p.y, p.z);
            let q = &self.0;
            (x * (q[0] * x + 2.0 * (q[1] * y + q[2] * z + q[3]))
                + y * (q[4] * y + 2.0 * (q[5] * z + q[6]))
                + z * (q[7] * z + 2.0 * q[8])
                + q[9])
            .max(0.0)
        }
    }

    let mut quadrics = vec![Quadric::default(); verts.len()];
    let mut v_tris: Vec<Vec<usize>> = vec![Vec::new(); verts.len()];
    let mut alive_tri = vec![true; tris.len()];
    let mut alive_vert = vec![true; verts.len()];
    // Survivor parent per original vert (v collapsed into u), for
    // edge_creases remapping at output time (audit A15 residual).
    let mut collapse_parent: Vec<usize> = (0..verts.len()).collect();

    for (ti, (t, _, _)) in tris.iter().enumerate() {
        let p0 = verts[t[0]];
        let p1 = verts[t[1]];
        let p2 = verts[t[2]];
        let cr = (p1 - p0).cross(p2 - p0);
        let area2 = cr.len();
        if area2 > 1e-12 {
            let scale = (area2 * 0.5).sqrt().max(1e-4) / area2;
            let nw = cr * scale;
            let dw = -nw.dot(p0);
            let pq = Quadric::from_plane(nw.x, nw.y, nw.z, dw);
            for &vi in t {
                quadrics[vi].add_assign(&pq);
            }
        }
        for &vi in t {
            v_tris[vi].push(ti);
        }
    }

    #[derive(Clone, Copy)]
    struct EdgeItem {
        cost: f64,
        u: usize,
        v: usize,
        ver_u: u32,
        ver_v: u32,
        best_pt: Vec3,
    }
    impl PartialEq for EdgeItem {
        fn eq(&self, other: &Self) -> bool {
            self.cost.total_cmp(&other.cost) == Ordering::Equal
                && self.u == other.u
                && self.v == other.v
        }
    }
    impl Eq for EdgeItem {}
    impl PartialOrd for EdgeItem {
        fn partial_cmp(&self, other: &Self) -> Option<Ordering> { Some(self.cmp(other)) }
    }
    impl Ord for EdgeItem {
        fn cmp(&self, other: &Self) -> Ordering {
            other.cost.total_cmp(&self.cost).then_with(|| self.u.cmp(&other.u)).then_with(|| self.v.cmp(&other.v))
        }
    }

    let qem_aabb_pad: f64 = 0.25;
    let qem_det_eps: f64 = 1e-8;
    let eval_edge = |u: usize, v: usize, verts: &[Vec3], quadrics: &[Quadric]| -> (f64, Vec3) {
        let q = quadrics[u].add(&quadrics[v]);
        let pu = verts[u];
        let pv = verts[v];
        let pm = (pu + pv) * 0.5;
        let mut best = (q.eval(pm), pm);
        let eu = q.eval(pu);
        if eu < best.0 { best = (eu, pu); }
        let ev = q.eval(pv);
        if ev < best.0 { best = (ev, pv); }

        // Exact Garland-Heckbert 3x3 symmetric QEM optimal point: A * x = -b
        let a00 = q.0[0]; let a01 = q.0[1]; let a02 = q.0[2]; let b0 = -q.0[3];
        let a11 = q.0[4]; let a12 = q.0[5]; let b1 = -q.0[6];
        let a22 = q.0[7]; let b2 = -q.0[8];
        let c00 = a11 * a22 - a12 * a12;
        let c01 = a02 * a12 - a01 * a22;
        let c02 = a01 * a12 - a02 * a11;
        let det = a00 * c00 + a01 * c01 + a02 * c02;
        if det.abs() > qem_det_eps {
            let inv_d = 1.0 / det;
            let c11 = a00 * a22 - a02 * a02;
            let c12 = a01 * a02 - a00 * a12;
            let c22 = a00 * a11 - a01 * a01;
            let opt = Vec3::new(
                (c00 * b0 + c01 * b1 + c02 * b2) * inv_d,
                (c01 * b0 + c11 * b1 + c12 * b2) * inv_d,
                (c02 * b0 + c12 * b1 + c22 * b2) * inv_d,
            );
            let elen = (pu - pv).len() * qem_aabb_pad;
            let mn = Vec3::new(pu.x.min(pv.x) - elen, pu.y.min(pv.y) - elen, pu.z.min(pv.z) - elen);
            let mx = Vec3::new(pu.x.max(pv.x) + elen, pu.y.max(pv.y) + elen, pu.z.max(pv.z) + elen);
            if opt.x.is_finite() && opt.y.is_finite() && opt.z.is_finite()
                && opt.x >= mn.x && opt.x <= mx.x
                && opt.y >= mn.y && opt.y <= mx.y
                && opt.z >= mn.z && opt.z <= mx.z
            {
                let eo = q.eval(opt);
                if eo < best.0 {
                    best = (eo, opt);
                }
            }
        }
        let len_pen = (pu - pv).len_sq() * 1e-10;
        (best.0 + len_pen, best.1)
    };

    let mut vert_ver = vec![0u32; verts.len()];
    let mut seen_edges: HashSet<(usize, usize)> = HashSet::with_capacity(tris.len() * 2);
    let mut heap: BinaryHeap<EdgeItem> = BinaryHeap::with_capacity(tris.len() * 2);

    for (t, _, _) in &tris {
        for &(a, b) in &[(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
            let e = if a < b { (a, b) } else { (b, a) };
            if seen_edges.insert(e) {
                let (cost, best_pt) = eval_edge(e.0, e.1, &verts, &quadrics);
                heap.push(EdgeItem { cost, u: e.0, v: e.1, ver_u: 0, ver_v: 0, best_pt });
            }
        }
    }

    let mut live_count = orig_tris;
    let mut collapses_done = 0usize;
    let mut nbrs_u: Vec<usize> = Vec::with_capacity(16);
    let mut nbrs_v: Vec<usize> = Vec::with_capacity(16);

    while live_count > goal {
        let Some(item) = heap.pop() else { break };
        let (u, v) = (item.u, item.v);
        if !alive_vert[u] || !alive_vert[v] || vert_ver[u] != item.ver_u || vert_ver[v] != item.ver_v {
            continue;
        }

        // Gather neighbors of u and v across live incident triangles
        nbrs_u.clear();
        nbrs_v.clear();
        let mut shared_tris = 0usize;
        for &ti in &v_tris[u] {
            if !alive_tri[ti] { continue; }
            let t = tris[ti].0;
            let has_v = t[0] == v || t[1] == v || t[2] == v;
            if has_v { shared_tris += 1; }
            for &w in &t {
                if w != u && !nbrs_u.contains(&w) { nbrs_u.push(w); }
            }
        }
        if shared_tris != 1 && shared_tris != 2 {
            // Non-manifold edge (>2 shared tris) or disjoint verts:
            // never collapse. Boundary edges (1 shared tri) collapse
            // under the boundary link condition below (audit A15
            // residual: they were previously skipped permanently,
            // stalling open-sheet decimation near the interior floor).
            continue;
        }
        for &ti in &v_tris[v] {
            if !alive_tri[ti] { continue; }
            for &w in &tris[ti].0 {
                if w != v && !nbrs_v.contains(&w) { nbrs_v.push(w); }
            }
        }

        // Full Edelsbrunner Link-Condition:
        // 0-simplex: lk(u) ∩ lk(v) must equal the 2 opposite vertices (c0, c1) of the shared tris.
        // 1-simplex: (c0, c1) cannot simultaneously form surviving triangles with both u and v
        // (which collapses a 4-tri tetrahedron component into two zero-volume opposing triangles).
        let mut common_verts = [0usize; 2];
        let mut common = 0usize;
        for &w in &nbrs_u {
            if w != v && nbrs_v.contains(&w) {
                if common < 2 {
                    common_verts[common] = w;
                }
                common += 1;
            }
        }
        if shared_tris == 1 {
            // Boundary link condition: exactly the single opposite
            // vertex of the one shared triangle may be common.
            if common != 1 {
                continue;
            }
        } else {
            if common != 2 {
                continue;
            }
            let (c0, c1) = (common_verts[0], common_verts[1]);
            let u_has_c0c1 = v_tris[u].iter().any(|&ti| {
                alive_tri[ti] && {
                    let t = tris[ti].0;
                    t.contains(&c0) && t.contains(&c1)
                }
            });
            let v_has_c0c1 = v_tris[v].iter().any(|&ti| {
                alive_tri[ti] && {
                    let t = tris[ti].0;
                    t.contains(&c0) && t.contains(&c1)
                }
            });
            if u_has_c0c1 && v_has_c0c1 {
                continue;
            }
        }

        // Normal-flip & degeneracy check on all surviving incident triangles
        let new_p = item.best_pt;
        if !new_p.is_finite() {
            continue;
        }
        let mut bad = false;
        for &ti in v_tris[u].iter().chain(v_tris[v].iter()) {
            if !alive_tri[ti] { continue; }
            let t = tris[ti].0;
            if (t[0] == u || t[1] == u || t[2] == u) && (t[0] == v || t[1] == v || t[2] == v) {
                continue; // collapsed triangle
            }
            let old_n = (verts[t[1]] - verts[t[0]]).cross(verts[t[2]] - verts[t[0]]);
            let old_l = old_n.len();
            if old_l < 1e-12 { continue; }
            let p0 = if t[0] == u || t[0] == v { new_p } else { verts[t[0]] };
            let p1 = if t[1] == u || t[1] == v { new_p } else { verts[t[1]] };
            let p2 = if t[2] == u || t[2] == v { new_p } else { verts[t[2]] };
            let new_n = (p1 - p0).cross(p2 - p0);
            let new_l = new_n.len();
            if new_l < 1e-12 || (old_n.dot(new_n) / (old_l * new_l)) < 0.25 {
                bad = true;
                break;
            }
        }
        if bad {
            continue;
        }

        // Interpolate per-vertex and seam-safe per-corner attributes along u->v (audit A15).
        {
            let (pu, pv) = (verts[u], verts[v]);
            let edge_len2 = (pv - pu).len_sq();
            let t = if edge_len2 > 1e-24 {
                ((new_p - pu).dot(pv - pu) / edge_len2).clamp(0.0, 1.0)
            } else {
                0.5
            };
            let t32 = t as f32;
            let uv_match = |a: [f32; 2], b: [f32; 2]| {
                (a[0] - b[0]).abs() < 1e-4 && (a[1] - b[1]).abs() < 1e-4
            };
            let mut chart_uvs: Vec<([f32; 2], [f32; 2])> = Vec::new();
            let mut chart_cols: Vec<([f32; 4], [f32; 4])> = Vec::new();
            let mut chart_cns: Vec<[Vec3; 2]> = Vec::new();
            let mut chart_layers: Vec<Vec<([f32; 2], [f32; 2])>> = vec![Vec::new(); layer_names.len()];
            for &ti in v_tris[u].iter().chain(v_tris[v].iter()) {
                if !alive_tri[ti] {
                    continue;
                }
                let tv = tris[ti].0;
                let cu = tv.iter().position(|&x| x == u);
                let cv = tv.iter().position(|&x| x == v);
                if let (Some(cu), Some(cv)) = (cu, cv) {
                    if let Some(ref uvs) = tri_uvs[ti] {
                        chart_uvs.push((uvs[cu], uvs[cv]));
                    }
                    if let Some(ref cols) = tri_cols[ti] {
                        chart_cols.push((cols[cu], cols[cv]));
                    }
                    if let Some(ref cns) = tri_cns[ti] {
                        chart_cns.push([cns[cu], cns[cv]]);
                    }
                    for (li, _) in layer_names.iter().enumerate() {
                        if let Some(ref luvs) = tri_layers[li][ti] {
                            chart_layers[li].push((luvs[cu], luvs[cv]));
                        }
                    }
                }
            }
            for &ti in v_tris[u].iter().chain(v_tris[v].iter()) {
                if !alive_tri[ti] {
                    continue;
                }
                let tv = tris[ti].0;
                if tv.contains(&u) && tv.contains(&v) {
                    continue;
                }
                let (c_end, is_v) = if let Some(ci) = tv.iter().position(|&x| x == u) {
                    (ci, false)
                } else if let Some(ci) = tv.iter().position(|&x| x == v) {
                    (ci, true)
                } else {
                    continue;
                };
                if let Some(ref mut uvs) = tri_uvs[ti] {
                    let cur = uvs[c_end];
                    if let Some(&(ua, ub)) = chart_uvs
                        .iter()
                        .find(|&&(ua, ub)| uv_match(cur, if is_v { ub } else { ua }))
                    {
                        uvs[c_end] = [
                            ua[0] + (ub[0] - ua[0]) * t32,
                            ua[1] + (ub[1] - ua[1]) * t32,
                        ];
                    }
                }
                if let Some(ref mut cols) = tri_cols[ti] {
                    let cur = cols[c_end];
                    let col_match = |a: [f32; 4], b: [f32; 4]| {
                        (a[0] - b[0]).abs() < 1e-4
                            && (a[1] - b[1]).abs() < 1e-4
                            && (a[2] - b[2]).abs() < 1e-4
                            && (a[3] - b[3]).abs() < 1e-4
                    };
                    if let Some(&(ca, cb)) = chart_cols
                        .iter()
                        .find(|&&(ca, cb)| col_match(cur, if is_v { cb } else { ca }))
                        .or_else(|| chart_cols.first())
                    {
                        cols[c_end] = [
                            ca[0] + (cb[0] - ca[0]) * t32,
                            ca[1] + (cb[1] - ca[1]) * t32,
                            ca[2] + (cb[2] - ca[2]) * t32,
                            ca[3] + (cb[3] - ca[3]) * t32,
                        ];
                    }
                }
                if let Some(ref mut cns) = tri_cns[ti] {
                    let cur = cns[c_end];
                    if let Some(&[na, nb]) = chart_cns
                        .iter()
                        .find(|&&[na, nb]| (if is_v { nb } else { na }).dot(cur) > 0.999)
                        .or_else(|| chart_cns.first())
                    {
                        let n = na * (1.0 - t) + nb * t;
                        cns[c_end] = if n.len_sq() > 1e-24 { n.normalized() } else { na };
                    }
                }
                for (li, _) in layer_names.iter().enumerate() {
                    if let Some(ref mut luvs) = tri_layers[li][ti] {
                        let cur = luvs[c_end];
                        if let Some(&(ua, ub)) = chart_layers[li]
                            .iter()
                            .find(|&&(ua, ub)| uv_match(cur, if is_v { ub } else { ua }))
                        {
                            luvs[c_end] = [
                                ua[0] + (ub[0] - ua[0]) * t32,
                                ua[1] + (ub[1] - ua[1]) * t32,
                            ];
                        }
                    }
                }
            }
            if !vert_normals_work.is_empty() {
                let n = vert_normals_work[u] * (1.0 - t) + vert_normals_work[v] * t;
                if n.len_sq() > 1e-24 {
                    vert_normals_work[u] = n.normalized();
                }
            }
            if !skin_work.is_empty() {
                let (sa, sb) = (skin_work[u].radius, skin_work[v].radius);
                skin_work[u] = crate::core::mesh::SkinVertex {
                    radius: [sa[0] + (sb[0] - sa[0]) * t32, sa[1] + (sb[1] - sa[1]) * t32],
                    root: skin_work[u].root || skin_work[v].root,
                };
            }
            if !mask_work.is_empty() {
                mask_work[u] = mask_work[u] * (1.0 - t32) + mask_work[v] * t32;
            }
            if !vcrease_work.is_empty() {
                vcrease_work[u] = vcrease_work[u].max(vcrease_work[v]);
            }
            collapse_parent[v] = u;
            collapses_done += 1;
        }
        // Perform collapse: merge v into u at new_p
        verts[u] = new_p;
        quadrics[u] = quadrics[u].add(&quadrics[v]);
        alive_vert[v] = false;
        vert_ver[u] = vert_ver[u].wrapping_add(1);

        let moved = std::mem::take(&mut v_tris[v]);
        for ti in moved {
            if !alive_tri[ti] { continue; }
            let t = &mut tris[ti].0;
            if t[0] == u || t[1] == u || t[2] == u {
                alive_tri[ti] = false;
                live_count = live_count.saturating_sub(1);
            } else {
                for slot in t.iter_mut() {
                    if *slot == v { *slot = u; }
                }
                v_tris[u].push(ti);
            }
        }
        v_tris[u].retain(|&ti| alive_tri[ti]);

        // Re-score incident edges of u
        let mut uniq_n: Vec<usize> = Vec::with_capacity(16);
        for &ti in &v_tris[u] {
            for &w in &tris[ti].0 {
                if w != u && alive_vert[w] && !uniq_n.contains(&w) {
                    uniq_n.push(w);
                }
            }
        }
        for w in uniq_n {
            let (a, b) = if u < w { (u, w) } else { (w, u) };
            let (cost, best_pt) = eval_edge(a, b, &verts, &quadrics);
            heap.push(EdgeItem { cost, u: a, v: b, ver_u: vert_ver[a], ver_v: vert_ver[b], best_pt });
        }
    }

    // Audit A15 residual: zero-progress decimation (every edge
    // rejected by link/flip guards) used to return an unchanged mesh
    // as Ok. Partial progress still returns the best-effort result.
    if collapses_done == 0 && live_count > goal {
        return Err(format!(
            "[CHECK] decimate: no edge collapse possible without violating link/flip guards; {live_count} triangles remain (target {goal})"
        ));
    }

    // Compact live vertices and triangles into output PolyMesh,
    // carrying per-vertex attributes through the compaction remap
    // (audit A15 residual: previously only materials/surfaces copied).
    let mut out = PolyMesh::new();
    out.materials = mesh.materials.clone();
    out.surfaces = mesh.surfaces.clone();
    out.smooth_angle_deg = mesh.smooth_angle_deg;
    out.weighted_normals = mesh.weighted_normals;
    out.pivot = mesh.pivot;
    out.name = mesh.name.clone();
    out.active_uv_layer = mesh.active_uv_layer.clone();
    out.active_color_layer = mesh.active_color_layer.clone();
    let mut remap: Vec<Option<usize>> = vec![None; verts.len()];
    let mut out_orig: Vec<usize> = Vec::new();
    let mut out_layers: BTreeMap<String, Vec<Vec<[f32; 2]>>> = BTreeMap::new();
    for (li, has) in has_layer.iter().enumerate() {
        if *has {
            out_layers.insert(layer_names[li].clone(), Vec::new());
        }
    }
    let mut out_color_layers: BTreeMap<String, Vec<Vec<[f32; 4]>>> = BTreeMap::new();
    for (ci, has) in has_color_layer.iter().enumerate() {
        if *has {
            out_color_layers.insert(color_names[ci].clone(), Vec::new());
        }
    }
    for (ti, (t, mat_id, tags)) in tris.into_iter().enumerate() {
        if !alive_tri[ti] { continue; }
        let mut nv = SmallVec::<[usize; 4]>::new();
        for vi in t {
            let mapped = match remap[vi] {
                Some(id) => id,
                None => {
                    let id = out.add_vert(verts[vi]);
                    remap[vi] = Some(id);
                    out_orig.push(vi);
                    id
                }
            };
            nv.push(mapped);
        }
        let fi = out.add_face(nv, op_id, None);
        out.faces[fi].mat_id = mat_id;
        out.faces[fi].tags = tags;
        out.faces[fi].face_set = tri_face_set[ti];
        if tri_sharp_face[ti] {
            out.sharp_faces.insert(fi);
        }
        if has_any_uv {
            out.faces[fi].uvs = tri_uvs[ti]
                .map(|a| a.to_vec())
                .unwrap_or_else(|| vec![[0.0, 0.0]; 3]);
        }
        if has_any_col {
            out.faces[fi].colors = tri_cols[ti]
                .map(|a| a.to_vec())
                .unwrap_or_else(|| vec![[1.0, 1.0, 1.0, 1.0]; 3]);
        }
        if has_any_cn {
            if let Some(cns) = tri_cns[ti] {
                out.faces[fi].corner_normals = cns.to_vec();
            }
        }
        for (li, has) in has_layer.iter().enumerate() {
            if *has {
                let row = tri_layers[li][ti].map(|a| a.to_vec()).unwrap_or_default();
                out_layers
                    .get_mut(&layer_names[li])
                    .expect("decimate output layer seeded above")
                    .push(row);
            }
        }
        for (ci, has) in has_color_layer.iter().enumerate() {
            if *has {
                let row = tri_color_layers[ci][ti].map(|a| a.to_vec()).unwrap_or_default();
                out_color_layers
                    .get_mut(&color_names[ci])
                    .expect("decimate output color layer seeded above")
                    .push(row);
            }
        }
    }
    out.uv_layers = out_layers;
    out.color_layers = out_color_layers;
    if !vert_normals_work.is_empty() {
        out.vertex_normals = out_orig.iter().map(|&oi| vert_normals_work[oi]).collect();
    }
    if !skin_work.is_empty() {
        out.skin_vertices = out_orig.iter().map(|&oi| skin_work[oi].clone()).collect();
    }
    if !mask_work.is_empty() {
        out.sculpt_mask = out_orig.iter().map(|&oi| mask_work[oi]).collect();
    }
    if !vcrease_work.is_empty() {
        for (ni, &oi) in out_orig.iter().enumerate() {
            if vcrease_work[oi] > 1e-6 {
                out.set_vertex_crease(ni, vcrease_work[oi]);
            }
        }
    }
    let remap_collapsed_edge = |a: usize, b: usize, parent: &[usize], remap: &[Option<usize>]| -> Option<(usize, usize)> {
        fn root(parent: &[usize], mut x: usize) -> usize {
            loop {
                let p = parent[x];
                if p == x { break x; }
                x = p;
            }
        }
        if a >= parent.len() || b >= parent.len() { return None; }
        let (ra, rb) = (root(parent, a), root(parent, b));
        if ra == rb { return None; }
        let (oa, ob) = (remap[ra]?, remap[rb]?);
        Some(edge_key(oa, ob))
    };
    if !mesh.edge_creases.is_empty() {
        let mut creases: BTreeMap<(usize, usize), f32> = BTreeMap::new();
        for (&(a, b), &w) in &mesh.edge_creases {
            if let Some(k) = remap_collapsed_edge(a, b, &collapse_parent, &remap) {
                let e = creases.entry(k).or_insert(w);
                if w > *e { *e = w; }
            }
        }
        out.edge_creases = creases;
    }
    for &(a, b) in &mesh.sharp_edges {
        if let Some(k) = remap_collapsed_edge(a, b, &collapse_parent, &remap) {
            out.sharp_edges.insert(k);
        }
    }
    for &(a, b) in &mesh.uv_seams {
        if let Some(k) = remap_collapsed_edge(a, b, &collapse_parent, &remap) {
            out.uv_seams.insert(k);
        }
    }
    if !mesh.named_attributes.is_empty() {
        // Transfer Point/Face/FaceCorner named attributes keeping decimated UVs/seams intact.
        let saved_uvs: Vec<Vec<[f32; 2]>> = out.faces.iter().map(|f| f.uvs.clone()).collect();
        let saved_layers = out.uv_layers.clone();
        let saved_cols: Vec<Vec<[f32; 4]>> = out.faces.iter().map(|f| f.colors.clone()).collect();
        let saved_cns: Vec<Vec<Vec3>> = out.faces.iter().map(|f| f.corner_normals.clone()).collect();
        let mut tmp = out.clone();
        tmp.transfer_attributes_nearest_barycentric(mesh);
        out.named_attributes = tmp.named_attributes;
        let _ = (saved_uvs, saved_layers, saved_cols, saved_cns);
    }
    out.ensure_outward_winding();
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid_with_attributes(n: usize) -> PolyMesh {
        let mut m = PolyMesh::new();
        for y in 0..n {
            for x in 0..n {
                m.add_vert(Vec3::new(x as f64, y as f64, 0.0));
            }
        }
        for r in 0..n - 1 {
            for c in 0..n - 1 {
                let a = r * n + c;
                m.add_face(smallvec::smallvec![a, a + 1, a + n + 1, a + n], 1, None);
            }
        }
        let denom = (n - 1) as f64;
        let vert_uv: Vec<[f32; 2]> = m
            .verts
            .iter()
            .map(|p| [(p.x / denom) as f32, (p.y / denom) as f32])
            .collect();
        let vert_col: Vec<[f32; 4]> = m
            .verts
            .iter()
            .map(|p| [(p.x / denom) as f32, (p.y / denom) as f32, 0.5, 1.0])
            .collect();
        for f in &mut m.faces {
            f.uvs = f.verts.iter().map(|&vi| vert_uv[vi]).collect();
            f.colors = f.verts.iter().map(|&vi| vert_col[vi]).collect();
        }
        m.uv_layers.insert(
            "L2".to_string(),
            m.faces
                .iter()
                .map(|f| {
                    f.verts
                        .iter()
                        .map(|&vi| [vert_uv[vi][0] * 2.0, vert_uv[vi][1] * 2.0])
                        .collect()
                })
                .collect(),
        );
        m.vertex_normals = vec![Vec3::Z; n * n];
        m.skin_vertices = vec![
            crate::core::mesh::SkinVertex {
                radius: [0.3, 0.3],
                root: false,
            };
            n * n
        ];
        m
    }

    #[test]
    fn decimate_preserves_uv_colors_layers_and_vertex_data() {
        // Audit A15 residual: decimate output dropped UVs/colors/
        // named layers/vertex layers entirely (PolyMesh::new subset).
        let mesh = grid_with_attributes(4);
        let out = decimate_mesh(&mesh, 0.4, None, 7).unwrap();
        assert!(out.faces.len() < 18, "decimated: {} faces", out.faces.len());
        assert!(out.faces.iter().all(|f| f.verts.len() == 3));
        assert!(
            out.faces.iter().all(|f| f.uvs.len() == 3),
            "corner UVs must survive decimation"
        );
        assert!(
            out.faces.iter().all(|f| f.colors.len() == 3),
            "corner colors must survive decimation"
        );
        assert!(out.faces.iter().all(|f| f.uvs.iter().all(|uv| (0.0..=1.0).contains(&uv[0]) && (0.0..=1.0).contains(&uv[1]))));
        let layer = &out.uv_layers["L2"];
        assert_eq!(layer.len(), out.faces.len(), "named layer stays aligned");
        assert!(layer.iter().all(|row| row.len() == 3));
        assert_eq!(out.vertex_normals.len(), out.verts.len());
        assert_eq!(out.skin_vertices.len(), out.verts.len());
    }

    #[test]
    fn decimate_preserves_uv_seam_splits_across_collapse() {
        // Audit A15: two adjacent UV islands on a 3x3 grid meeting along x=1 with
        // disjoint corner UVs must keep split UVs intact instead of averaging
        // across the seam to [0.5, *].
        let mut m = grid_with_attributes(3);
        m.mark_uv_seams(&[(1, 4), (4, 7)]);
        for f in &mut m.faces {
            let cent_x = f.verts.iter().map(|&vi| m.verts[vi].x).sum::<f64>() / 4.0;
            if cent_x < 1.0 {
                f.uvs = vec![[0.0, 0.0]; 4];
            } else {
                f.uvs = vec![[1.0, 0.0]; 4];
            }
        }
        let out = decimate_mesh(&m, 0.6, None, 9).unwrap();
        assert!(!out.uv_seams.is_empty(), "UV seams must survive decimation");
        for f in &out.faces {
            let is_left = f.verts.iter().all(|&vi| out.verts[vi].x <= 1.0 + 1e-6);
            let is_right = f.verts.iter().all(|&vi| out.verts[vi].x >= 1.0 - 1e-6);
            if is_left {
                assert!(f.uvs.iter().all(|uv| uv[0] < 0.01), "left island UV smeared: {:?}", f.uvs);
            } else if is_right {
                assert!(f.uvs.iter().all(|uv| uv[0] > 0.99), "right island UV smeared: {:?}", f.uvs);
            }
        }
    }

    #[test]
    fn decimate_open_grid_reduces_below_interior_only_floor() {
        // Audit A15 residual: boundary edges were skipped permanently,
        // so open sheets could barely decimate. Open grid at ratio
        // 0.2 (goal 4 tris) should get well below the interior-only
        // stall point.
        let mesh = grid_with_attributes(4);
        let out = decimate_mesh(&mesh, 0.2, None, 7).unwrap();
        assert!(
            out.faces.len() <= 8,
            "open grid should decimate past interior-only stall, got {} faces",
            out.faces.len()
        );
    }

    #[test]
    fn decimate_rejects_meshes_below_four_triangles_when_reducing() {
        // Audit A15 residual: Blender errors below 4 faces; a single
        // triangle asked to reduce used to return Ok(clone) silently.
        let mut tri = PolyMesh::new();
        for v in [
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
        ] {
            tri.add_vert(v);
        }
        tri.add_face(smallvec::smallvec![0, 1, 2], 1, None);
        let err = decimate_mesh(&tri, 0.5, None, 7).unwrap_err();
        assert!(err.contains("at least 4"), "got: {err}");
        // No reduction requested: identity clone stays Ok.
        assert!(decimate_mesh(&tri, 1.0, None, 7).is_ok());
    }
}

