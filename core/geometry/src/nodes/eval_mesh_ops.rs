use super::*;

fn cdt_in_circumcircle(a: [f64; 2], b: [f64; 2], c: [f64; 2], p: [f64; 2]) -> bool {
    let (ax, ay) = (a[0] - p[0], a[1] - p[1]);
    let (bx, by) = (b[0] - p[0], b[1] - p[1]);
    let (cx, cy) = (c[0] - p[0], c[1] - p[1]);
    let det = (ax * ax + ay * ay) * (bx * cy - cx * by)
        - (bx * bx + by * by) * (ax * cy - cx * ay)
        + (cx * cx + cy * cy) * (ax * by - bx * ay);
    det > 1e-10
}

fn cdt_lawson_relax(
    tris: &mut Vec<[usize; 3]>,
    pts2d: &[[f64; 2]],
    constrained: &std::collections::HashSet<(usize, usize)>,
) {
    let key = |u: usize, v: usize| if u < v { (u, v) } else { (v, u) };
    let max_iters = (tris.len() * 4).max(8);
    for _ in 0..max_iters {
        let mut flipped = false;
        'outer: for i in 0..tris.len() {
            for e in 0..3 {
                let u = tris[i][e];
                let v = tris[i][(e + 1) % 3];
                let opp_i = tris[i][(e + 2) % 3];
                if constrained.contains(&key(u, v)) {
                    continue;
                }
                for j in (i + 1)..tris.len() {
                    let pos_v = tris[j].iter().position(|&x| x == v);
                    let pos_u = tris[j].iter().position(|&x| x == u);
                    if let (Some(pv), Some(pu)) = (pos_v, pos_u) {
                        if (pv + 1) % 3 != pu {
                            continue;
                        }
                        let opp_j = tris[j][3 - pv - pu];
                        if opp_j == opp_i {
                            continue;
                        }
                        let (pa, pb, pc, pd) = (pts2d[u], pts2d[v], pts2d[opp_i], pts2d[opp_j]);
                        if cdt_cross2(pa, pc, pd) > 1e-12
                            && cdt_cross2(pd, pb, pc) > 1e-12
                            && cdt_in_circumcircle(pa, pb, pc, pd)
                        {
                            tris[i] = [opp_i, u, opp_j];
                            tris[j] = [opp_i, opp_j, v];
                            flipped = true;
                            break 'outer;
                        }
                    }
                }
            }
        }
        if !flipped {
            break;
        }
    }
}

fn cdt_resolve_self_intersections(loops: &[Vec<[f64; 2]>]) -> Vec<Vec<[f64; 2]>> {
    let mut segs: Vec<([f64; 2], [f64; 2])> = Vec::new();
    for lp in loops {
        for i in 0..lp.len() {
            segs.push((lp[i], lp[(i + 1) % lp.len()]));
        }
    }
    let mut has_crossing = false;
    let mut splits: Vec<Vec<(f64, [f64; 2])>> = vec![Vec::new(); segs.len()];
    for i in 0..segs.len() {
        for j in (i + 1)..segs.len() {
            if let Some((t, u, ip)) = cdt_seg_proper_intersect(segs[i].0, segs[i].1, segs[j].0, segs[j].1) {
                has_crossing = true;
                splits[i].push((t, ip));
                splits[j].push((u, ip));
            }
        }
    }
    if !has_crossing {
        return loops.to_vec();
    }

    let mut pts: Vec<[f64; 2]> = Vec::new();
    let mut snap = |p: [f64; 2]| -> usize {
        if let Some(pos) = pts.iter().position(|&q| (q[0] - p[0]).hypot(q[1] - p[1]) < 1e-8) {
            pos
        } else {
            let id = pts.len();
            pts.push(p);
            id
        }
    };
    let mut edges: Vec<(usize, usize)> = Vec::new();
    for (si, &(a, b)) in segs.iter().enumerate() {
        splits[si].sort_by(|x, y| x.0.total_cmp(&y.0));
        let mut chain = Vec::with_capacity(splits[si].len() + 2);
        chain.push(snap(a));
        for &(_, p) in &splits[si] {
            let id = snap(p);
            if chain.last().copied() != Some(id) {
                chain.push(id);
            }
        }
        let end_id = snap(b);
        if chain.last().copied() != Some(end_id) {
            chain.push(end_id);
        }
        for w in chain.windows(2) {
            if w[0] != w[1] {
                edges.push((w[0], w[1]));
            }
        }
    }
    let mut adj: Vec<Vec<(usize, f64)>> = vec![Vec::new(); pts.len()];
    for &(u, v) in &edges {
        if !adj[u].iter().any(|x| x.0 == v) {
            adj[u].push((v, (pts[v][1] - pts[u][1]).atan2(pts[v][0] - pts[u][0])));
        }
        if !adj[v].iter().any(|x| x.0 == u) {
            adj[v].push((u, (pts[u][1] - pts[v][1]).atan2(pts[u][0] - pts[v][0])));
        }
    }
    for nbrs in &mut adj {
        nbrs.sort_by(|a, b| a.1.total_cmp(&b.1));
    }
    let mut used = std::collections::HashSet::<(usize, usize)>::new();
    let mut regions: Vec<Vec<[f64; 2]>> = Vec::new();
    for u0 in 0..pts.len() {
        for &(v0, _) in &adj[u0] {
            if !used.insert((u0, v0)) {
                continue;
            }
            let mut cyc = vec![u0];
            let mut prev = u0;
            let mut cur = v0;
            let mut closed = false;
            for _ in 0..(edges.len() * 2 + 4) {
                cyc.push(cur);
                if cur == u0 {
                    closed = true;
                    break;
                }
                let nbrs = &adj[cur];
                let Some(pos) = nbrs.iter().position(|x| x.0 == prev) else { break };
                let next = nbrs[(pos + nbrs.len() - 1) % nbrs.len()].0;
                used.insert((cur, next));
                prev = cur;
                cur = next;
            }
            if closed && cyc.len() >= 4 {
                cyc.pop();
                let poly: Vec<[f64; 2]> = cyc.into_iter().map(|i| pts[i]).collect();
                if cdt_signed_area_2d(&poly) > 1e-10 {
                    let cent = [
                        poly.iter().map(|p| p[0]).sum::<f64>() / poly.len() as f64,
                        poly.iter().map(|p| p[1]).sum::<f64>() / poly.len() as f64,
                    ];
                    let test_pt = if cdt_point_in_poly_2d(cent, &poly) {
                        cent
                    } else {
                        [(poly[0][0] + poly[1][0] + poly[2][0]) / 3.0, (poly[0][1] + poly[1][1] + poly[2][1]) / 3.0]
                    };
                    let parity = loops.iter().filter(|lp| cdt_point_in_poly_2d(test_pt, lp)).count();
                    if parity % 2 == 1 {
                        regions.push(poly);
                    }
                }
            }
        }
    }
    regions
}

pub(crate) fn eval_fill_curve(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::FillCurve { curve } = kind else { unreachable!() };
    let val = graph.eval_node(curve, external, visiting, cache)?;
    let mut raw_splines: Vec<Vec<Vec3>> = Vec::new();
    match val {
        GeoValue::Curve(pts) => raw_splines.push(pts),
        GeoValue::AttributedCurve {
            points,
            handles_left,
            handles_right,
            spline_type,
            attributes,
        } => {
            raw_splines = super::curve::sample_attributed_curve_splines(
                &points,
                &handles_left,
                &handles_right,
                spline_type,
                &attributes,
            );
        }
        GeoValue::List(items) => {
            for item in items {
                if let Ok(pts) = GeometryNodeGraph::curve_points_of(item) {
                    raw_splines.push(pts);
                }
            }
        }
        _ => return Err(format!("[CHECK] FillCurve '{node_id}' expected Curve input")),
    }

    let mut clean_3d: Vec<Vec<Vec3>> = Vec::new();
    for sp in raw_splines {
        let mut c: Vec<Vec3> = Vec::with_capacity(sp.len());
        for p in sp {
            if c.last().is_none_or(|&prev| (prev - p).len_sq() > 1e-18) {
                c.push(p);
            }
        }
        if c.len() >= 2 && (c[0] - c[c.len() - 1]).len_sq() < 1e-18 {
            c.pop();
        }
        if c.len() >= 3 {
            clean_3d.push(c);
        }
    }
    if clean_3d.is_empty() {
        return Err("[CHECK] FillCurve needs at least 3 points".into());
    }

    let z0 = clean_3d[0][0].z;
    let is_xy = clean_3d
        .iter()
        .all(|lp| lp.iter().all(|p| (p.z - z0).abs() < 1e-8));
    let (origin, ex, ey) = if is_xy {
        (Vec3::new(0.0, 0.0, z0), Vec3::X, Vec3::Y)
    } else {
        let mut n = Vec3::ZERO;
        let lp = &clean_3d[0];
        for i in 0..lp.len() {
            let a = lp[i];
            let b = lp[(i + 1) % lp.len()];
            n.x += (a.y - b.y) * (a.z + b.z);
            n.y += (a.z - b.z) * (a.x + b.x);
            n.z += (a.x - b.x) * (a.y + b.y);
        }
        let n = if n.len_sq() > 1e-18 { n.normalized() } else { Vec3::Z };
        let ref_v = if n.z.abs() < 0.9 { Vec3::Z } else { Vec3::X };
        let u = ref_v.cross(n).normalized();
        let v = n.cross(u).normalized();
        (clean_3d[0][0], u, v)
    };

    let loops_2d_raw: Vec<Vec<[f64; 2]>> = clean_3d
        .iter()
        .map(|lp| {
            lp.iter()
                .map(|&p| {
                    let d = p - origin;
                    [d.dot(ex), d.dot(ey)]
                })
                .collect()
        })
        .collect();

    let regions_2d = cdt_resolve_self_intersections(&loops_2d_raw);
    let mut ccw_loops: Vec<Vec<[f64; 2]>> = Vec::with_capacity(regions_2d.len());
    for mut lp in regions_2d {
        let area = cdt_signed_area_2d(&lp);
        if area.abs() <= 1e-14 {
            continue;
        }
        if area < 0.0 {
            lp.reverse();
        }
        ccw_loops.push(lp);
    }
    if ccw_loops.is_empty() {
        return Err("[CHECK] FillCurve contour has zero area".into());
    }

    let mut depths: Vec<usize> = vec![0; ccw_loops.len()];
    let mut parent_of: Vec<Option<usize>> = vec![None; ccw_loops.len()];
    for i in 0..ccw_loops.len() {
        let probe = ccw_loops[i][0];
        let mut best_parent: Option<(usize, f64)> = None;
        for j in 0..ccw_loops.len() {
            if i == j {
                continue;
            }
            if cdt_point_in_poly_2d(probe, &ccw_loops[j]) {
                depths[i] += 1;
                let aj = cdt_signed_area_2d(&ccw_loops[j]);
                if best_parent.is_none_or(|(_, best_a)| aj < best_a) {
                    best_parent = Some((j, aj));
                }
            }
        }
        parent_of[i] = best_parent.map(|(j, _)| j);
    }

    let mut mesh = PolyMesh::new();
    let mut pts2d: Vec<[f64; 2]> = Vec::new();
    let mut vert_of = |p2: [f64; 2]| -> usize {
        if let Some(pos) = pts2d.iter().position(|&q| (q[0] - p2[0]).hypot(q[1] - p2[1]) < 1e-10) {
            return pos;
        }
        let id = mesh.add_vert(origin + ex * p2[0] + ey * p2[1]);
        pts2d.push(p2);
        id
    };
    let mut constrained: std::collections::HashSet<(usize, usize)> = std::collections::HashSet::new();
    let ek = |a: usize, b: usize| if a < b { (a, b) } else { (b, a) };

    let mut indexed_loops: Vec<Vec<(usize, [f64; 2])>> = Vec::with_capacity(ccw_loops.len());
    for (li, lp) in ccw_loops.iter().enumerate() {
        let mut ordered = lp.clone();
        if depths[li] % 2 == 1 {
            ordered.reverse();
        }
        let ring: Vec<(usize, [f64; 2])> = ordered.iter().map(|&p| (vert_of(p), p)).collect();
        for k in 0..ring.len() {
            constrained.insert(ek(ring[k].0, ring[(k + 1) % ring.len()].0));
        }
        indexed_loops.push(ring);
    }

    let mut all_tris: Vec<[usize; 3]> = Vec::new();
    for i in 0..indexed_loops.len() {
        if depths[i] % 2 != 0 {
            continue;
        }
        let mut outer = indexed_loops[i].clone();
        let mut holes: Vec<Vec<(usize, [f64; 2])>> = indexed_loops
            .iter()
            .enumerate()
            .filter(|(hi, _)| depths[*hi] % 2 == 1 && parent_of[*hi] == Some(i))
            .map(|(_, h)| h.clone())
            .collect();
        holes.sort_by(|a, b| {
            let max_x = |h: &[(usize, [f64; 2])]| h.iter().map(|(_, p)| p[0]).fold(f64::NEG_INFINITY, f64::max);
            max_x(b).total_cmp(&max_x(a))
        });
        for hole in holes {
            outer = cdt_bridge_hole(outer, hole);
        }
        all_tris.extend(cdt_ear_clip(&outer));
    }

    cdt_lawson_relax(&mut all_tris, &pts2d, &constrained);

    let (mut min_u, mut max_u, mut min_v, mut max_v) =
        (f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY);
    for &p in &pts2d {
        min_u = min_u.min(p[0]);
        max_u = max_u.max(p[0]);
        min_v = min_v.min(p[1]);
        max_v = max_v.max(p[1]);
    }
    let su = (max_u - min_u).max(1e-9);
    let sv = (max_v - min_v).max(1e-9);
    for tri in all_tris {
        let fi = mesh.add_face(smallvec![tri[0], tri[1], tri[2]], 1, None);
        mesh.faces[fi].uvs = tri
            .iter()
            .map(|&vi| {
                let p = pts2d[vi];
                [((p[0] - min_u) / su) as f32, ((p[1] - min_v) / sv) as f32]
            })
            .collect();
    }
    Ok(GeoValue::Mesh(mesh))
}

pub(crate) fn eval_set_material(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::SetMaterial { input,
                material_index, } = kind else { unreachable!() };
    Ok(    {
                let (mut mesh, attributes) = match graph.eval_node(input, external, visiting, cache)? {
                    GeoValue::Attributed { mesh, attributes } => (mesh, attributes),
                    other => (GeometryNodeGraph::coerce_to_mesh(other)?, GeometryAttributes::new()),
                };
                for fi in 0..mesh.faces.len() {
                    let (centroid, normal) = face_centroid_normal(&mesh, fi);
                    let ctx = FieldContext {
                        index: fi,
                        count: mesh.faces.len(),
                        pos: centroid,
                        normal,
                        face_area: super::geometry_set_ops::face_area_of(&mesh, fi),
                        material_index: mesh.faces[fi].mat_id as i64,
                        ..Default::default()
                    };
                    let v = material_index.eval(&ctx);
                    if !v.is_finite() {
                        return Err(format!("[CHECK] SetMaterial '{node_id}': material index at face {fi} must be finite (got {v})"));
                    }
                    mesh.faces[fi].mat_id = v.round().clamp(0.0, u16::MAX as f64) as u16;
                }
                if attributes.is_empty() {
                    GeoValue::Mesh(mesh)
                } else {
                    GeoValue::Attributed { mesh, attributes }
                }
            })
}

pub(crate) fn eval_set_shade_smooth(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::SetShadeSmooth { input, smooth } = kind else { unreachable!() };
    Ok(    {
                let (mut mesh, attributes) = match graph.eval_node(input, external, visiting, cache)? {
                    GeoValue::Attributed { mesh, attributes } => (mesh, attributes),
                    other => (GeometryNodeGraph::coerce_to_mesh(other)?, GeometryAttributes::new()),
                };
                let mut all_smooth = !mesh.faces.is_empty();
                let mut all_flat = !mesh.faces.is_empty();
                for fi in 0..mesh.faces.len() {
                    let (centroid, normal) = face_centroid_normal(&mesh, fi);
                    let ctx = FieldContext {
                        index: fi,
                        count: mesh.faces.len(),
                        pos: centroid,
                        normal,
                        face_area: super::geometry_set_ops::face_area_of(&mesh, fi),
                        material_index: mesh.faces[fi].mat_id as i64,
                        ..Default::default()
                    };
                    let v = smooth.eval(&ctx);
                    if !v.is_finite() {
                        return Err(format!("[CHECK] SetShadeSmooth '{node_id}': smooth at face {fi} must be finite (got {v})"));
                    }
                    if v > 0.5 {
                        mesh.faces[fi].tags.retain(|t| t != "flat_shaded");
                        all_flat = false;
                    } else {
                        mesh.faces[fi].add_tag("flat_shaded");
                        all_smooth = false;
                    }
                }
                if all_smooth {
                    mesh.smooth_angle_deg = Some(180.0);
                } else if all_flat {
                    mesh.smooth_angle_deg = None;
                }
                if attributes.is_empty() {
                    GeoValue::Mesh(mesh)
                } else {
                    GeoValue::Attributed { mesh, attributes }
                }
            })
}

pub(crate) fn eval_extrude_mesh(
    graph: &GeometryNodeGraph,
    _node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::ExtrudeMesh { input, offset } = kind else { unreachable!() };
    Ok(    {
                let mesh = GeometryNodeGraph::coerce_to_mesh(graph.eval_node(input, external, visiting, cache)?)?;
                let off = Vec3::new(offset[0], offset[1], offset[2]);
                let mut edge_faces: BTreeMap<(usize, usize), Vec<usize>> = BTreeMap::new();
                for (fi, face) in mesh.faces.iter().enumerate() {
                    let m = face.verts.len();
                    for i in 0..m {
                        let a = face.verts[i];
                        let b = face.verts[(i + 1) % m];
                        let key = if a < b { (a, b) } else { (b, a) };
                        edge_faces.entry(key).or_default().push(fi);
                    }
                }
                let base_offset = mesh.verts.len();
                let mut out = mesh.clone();
                for v in &mesh.verts {
                    out.verts.push(*v + off);
                }
                for ((a, b), faces_here) in &edge_faces {
                    if faces_here.len() != 1 {
                        continue;
                    }
                    let src_face = &mesh.faces[faces_here[0]];
                    let mut wall = src_face.clone();
                    wall.verts = smallvec![*a, *b, base_offset + b, base_offset + a];
                    out.faces.push(wall);
                }
                GeoValue::Mesh(out)
            })
}

pub(crate) fn eval_extrude_mesh_mode(
    graph: &GeometryNodeGraph,
    _node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::ExtrudeMeshMode {
        input,
        offset,
        offset_scale,
        mode,
        individual,
        selection_field,
    } = kind else {
        unreachable!()
    };
    let mesh = GeometryNodeGraph::coerce_to_mesh(graph.eval_node(input, external, visiting, cache)?)?;
    let fixed_off = offset.map(|o| Vec3::new(o[0], o[1], o[2]) * *offset_scale);
    let mode_lc = mode.trim().to_ascii_lowercase();
    let count = if mode_lc == "vertices" || mode_lc == "verts" || mode_lc == "point" {
        mesh.verts.len()
    } else {
        mesh.faces.len().max(1)
    };
    let mut out = PolyMesh::new();
    out.materials = mesh.materials.clone();
    out.verts = mesh.verts.clone();

    let vnorms = vertex_normals(&mesh);
    let vert_off = |vi: usize| -> Vec3 { fixed_off.unwrap_or_else(|| vnorms[vi] * *offset_scale) };
    let face_off = |fi: usize| -> Vec3 {
        fixed_off.unwrap_or_else(|| mesh.face_normal(fi) * *offset_scale)
    };
    if mode_lc == "vertices" || mode_lc == "verts" || mode_lc == "point" {
        out.faces = mesh.faces.clone();
        for (vi, &p) in mesh.verts.iter().enumerate() {
            let selected = selection_field.as_ref().is_none_or(|fld| {
                let ctx = crate::nodes::spatial::field_ctx(vi, count, p, vnorms[vi]);
                fld.eval(&ctx) > 0.5
            });
            if selected {
                let nv = out.add_vert(p + vert_off(vi));
                out.add_face(smallvec![vi, nv], 1, Some("extrude_vert"));
                out.loose_edges.insert(crate::core::model::mesh::edge_key(vi, nv));
            }
        }
        return Ok(GeoValue::Mesh(out));
    }

    if mode_lc == "edges" || mode_lc == "edge" {
        out.faces = mesh.faces.clone();
        let mut seen = BTreeSet::new();
        let v_sel: Vec<bool> = (0..mesh.verts.len())
            .map(|vi| {
                selection_field.as_ref().is_none_or(|fld| {
                    let ctx = crate::nodes::spatial::field_ctx(
                        vi,
                        mesh.verts.len(),
                        mesh.verts[vi],
                        vnorms[vi],
                    );
                    fld.eval(&ctx) > 0.5
                })
            })
            .collect();
        let mut new_vert: BTreeMap<usize, usize> = BTreeMap::new();
        for face in &mesh.faces {
            let m = face.verts.len();
            for k in 0..m {
                let a = face.verts[k];
                let b = face.verts[(k + 1) % m];
                let key = if a < b { (a, b) } else { (b, a) };
                if !seen.insert(key) {
                    continue;
                }
                if v_sel[a] && v_sel[b] {
                    let na = *new_vert.entry(a).or_insert_with(|| out.add_vert(mesh.verts[a] + vert_off(a)));
                    let nb = *new_vert.entry(b).or_insert_with(|| out.add_vert(mesh.verts[b] + vert_off(b)));
                    let fi = out.add_face(smallvec![a, b, nb, na], face.op_id, Some("extrude_edge"));
                    out.faces[fi].mat_id = face.mat_id;
                }
            }
        }
        return Ok(GeoValue::Mesh(out));
    }

    let face_sel: Vec<bool> = (0..mesh.faces.len())
        .map(|fi| {
            let f = &mesh.faces[fi];
            let centroid = f.verts.iter().fold(Vec3::ZERO, |acc, &v| acc + mesh.verts[v])
                * (1.0 / f.verts.len().max(1) as f64);
            selection_field.as_ref().is_none_or(|fld| {
                let ctx = crate::nodes::spatial::field_ctx(fi, mesh.faces.len(), centroid, mesh.face_normal(fi));
                fld.eval(&ctx) > 0.5
            })
        })
        .collect();

    if *individual {
        for (fi, face) in mesh.faces.iter().enumerate() {
            if !face_sel[fi] {
                out.faces.push(face.clone());
                continue;
            }
            let f_off = face_off(fi);
            let m = face.verts.len();
            let mut top = smallvec::SmallVec::<[usize; 4]>::with_capacity(m);
            for &vi in &face.verts {
                top.push(out.add_vert(mesh.verts[vi] + f_off));
            }
            let mut cap = face.clone();
            cap.verts = top.clone();
            cap.add_tag("extrude_top");
            out.faces.push(cap);
            for k in 0..m {
                let kn = (k + 1) % m;
                let side_fi = out.add_face(
                    smallvec![face.verts[k], face.verts[kn], top[kn], top[k]],
                    face.op_id,
                    Some("extrude_side"),
                );
                out.faces[side_fi].mat_id = face.mat_id;
            }
        }
    } else {
        let mut dir_edge_faces: BTreeMap<(usize, usize), Vec<(usize, usize, usize)>> = BTreeMap::new();
        let mut accum_off: BTreeMap<usize, (Vec3, usize)> = BTreeMap::new();
        for (fi, face) in mesh.faces.iter().enumerate() {
            if face_sel[fi] {
                let f_off = face_off(fi);
                for &vi in &face.verts {
                    let e = accum_off.entry(vi).or_insert((Vec3::ZERO, 0));
                    e.0 += f_off;
                    e.1 += 1;
                }
            }
        }
        let mut vert_shifted: BTreeMap<usize, usize> = BTreeMap::new();
        for (vi, (sum_off, cnt)) in accum_off {
            let avg_off = sum_off * (1.0 / cnt.max(1) as f64);
            vert_shifted.insert(vi, out.add_vert(mesh.verts[vi] + avg_off));
        }
        for (fi, face) in mesh.faces.iter().enumerate() {
            if !face_sel[fi] {
                out.faces.push(face.clone());
                continue;
            }
            let m = face.verts.len();
            let top: smallvec::SmallVec<[usize; 4]> =
                face.verts.iter().map(|vi| vert_shifted[vi]).collect();
            let mut cap = face.clone();
            cap.verts = top;
            cap.add_tag("extrude_top");
            out.faces.push(cap);
            for k in 0..m {
                let a = face.verts[k];
                let b = face.verts[(k + 1) % m];
                let key = if a < b { (a, b) } else { (b, a) };
                dir_edge_faces.entry(key).or_default().push((a, b, fi));
            }
        }
        for (_, entries) in dir_edge_faces {
            if entries.len() == 1 {
                let (a, b, sfi) = entries[0];
                let na = vert_shifted[&a];
                let nb = vert_shifted[&b];
                let side_fi = out.add_face(smallvec![a, b, nb, na], mesh.faces[sfi].op_id, Some("extrude_side"));
                out.faces[side_fi].mat_id = mesh.faces[sfi].mat_id;
            }
        }
    }
    Ok(GeoValue::Mesh(out))
}

pub(crate) fn eval_mesh_to_curve(
    graph: &GeometryNodeGraph,
    _node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::MeshToCurve { mesh } = kind else { unreachable!() };
    Ok(    {
                let m = GeometryNodeGraph::coerce_to_mesh(graph.eval_node(mesh, external, visiting, cache)?)?;
                let mut edge_faces: BTreeMap<(usize, usize), Vec<usize>> = BTreeMap::new();
                for (fi, face) in m.faces.iter().enumerate() {
                    let n = face.verts.len();
                    for i in 0..n {
                        let a = face.verts[i];
                        let b = face.verts[(i + 1) % n];
                        let key = if a < b { (a, b) } else { (b, a) };
                        edge_faces.entry(key).or_default().push(fi);
                    }
                }
                let mut adjacency: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
                for ((a, b), faces_here) in &edge_faces {
                    if faces_here.len() == 1 {
                        adjacency.entry(*a).or_default().push(*b);
                        adjacency.entry(*b).or_default().push(*a);
                    }
                }
                if adjacency.is_empty() {
                    return Err("[CHECK] MeshToCurve found no boundary edges (closed mesh?)".into());
                }
                for v in adjacency.values_mut() {
                    v.sort_unstable();
                }
                let Some(&start) = adjacency.keys().next() else {
                    return Err("[CHECK] MeshToCurve found no boundary edges (closed mesh?)".into());
                };
                let mut visited: BTreeSet<usize> = BTreeSet::new();
                let mut curve_pts = Vec::new();
                let mut current = start;
                loop {
                    curve_pts.push(m.verts[current]);
                    visited.insert(current);
                    let next = adjacency
                        .get(&current)
                        .and_then(|ns| ns.iter().copied().find(|n| !visited.contains(n)));
                    match next {
                        Some(n) if n != start => current = n,
                        _ => break,
                    }
                }
                GeoValue::Curve(curve_pts)
            })
}

pub(crate) fn eval_geometry_to_instance(
    graph: &GeometryNodeGraph,
    _node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::GeometryToInstance { geometry } = kind else { unreachable!() };
    Ok(    {
                let mesh = GeometryNodeGraph::coerce_to_mesh(graph.eval_node(geometry, external, visiting, cache)?)?;
                GeoValue::Instances(vec![GeoInstance {
                    mesh,
                    pos: Vec3::ZERO,
                    normal: Vec3::Z,
                    yaw_rad: 0.0,
                    rot_deg: [0.0; 3],
                    scale: Vec3::new(1.0, 1.0, 1.0),
                }])
            })
}

pub(crate) fn eval_separate_vector(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::SeparateVector { input,
                domain,
                vector_field,
                dest_x,
                dest_y,
                dest_z, } = kind else { unreachable!() };
    Ok(    {
                let (mesh, mut attributes) =
                    graph.eval_mesh_attributed(input, external, visiting, cache)?;
                let dom = geometry_set_ops::parse_domain(domain)
                    .map_err(|e| format!("[CHECK] SeparateVector '{node_id}': {e}"))?;
                let set = crate::core::model::geometry_set::GeometrySet::with_mesh(mesh.clone());
                let values = geometry_set_ops::evaluate_vector_on_domain(
                    &set, "mesh", dom, vector_field, 0,
                )
                .map_err(|e| format!("[CHECK] SeparateVector '{node_id}': {e}"))?;
                let xs: Vec<f64> = values.iter().map(|v| v.x).collect();
                let ys: Vec<f64> = values.iter().map(|v| v.y).collect();
                let zs: Vec<f64> = values.iter().map(|v| v.z).collect();
                attributes.set(
                    &mesh,
                    0,
                    NamedAttribute::new(dest_x.clone(), dom, AttributeStorage::Float(xs)),
                )?;
                attributes.set(
                    &mesh,
                    0,
                    NamedAttribute::new(dest_y.clone(), dom, AttributeStorage::Float(ys)),
                )?;
                attributes.set(
                    &mesh,
                    0,
                    NamedAttribute::new(dest_z.clone(), dom, AttributeStorage::Float(zs)),
                )?;
                GeoValue::Attributed { mesh, attributes }
            })
}

pub(crate) fn eval_combine_vector(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::CombineVector { input,
                dest_attribute,
                domain,
                x_field,
                y_field,
                z_field, } = kind else { unreachable!() };
    Ok(    {
                let (mesh, mut attributes) =
                    graph.eval_mesh_attributed(input, external, visiting, cache)?;
                let dom = geometry_set_ops::parse_domain(domain)
                    .map_err(|e| format!("[CHECK] CombineVector '{node_id}': {e}"))?;
                let combined = VectorFieldExpr::CombineXYZ {
                    x: x_field.clone(),
                    y: y_field.clone(),
                    z: z_field.clone(),
                };
                let set = crate::core::model::geometry_set::GeometrySet::with_mesh(mesh.clone());
                let values = geometry_set_ops::evaluate_vector_on_domain(
                    &set, "mesh", dom, &combined, 0,
                )
                .map_err(|e| format!("[CHECK] CombineVector '{node_id}': {e}"))?;
                attributes.set(
                    &mesh,
                    0,
                    NamedAttribute::new(
                        dest_attribute.clone(),
                        dom,
                        AttributeStorage::Float3(values),
                    ),
                )?;
                GeoValue::Attributed { mesh, attributes }
            })
}

pub(crate) fn eval_separate_color(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::SeparateColor { input,
                domain,
                color_field,
                dest_r,
                dest_g,
                dest_b,
                dest_a,
                mode, } = kind else { unreachable!() };
    Ok(    {
                let mode_lc = mode.trim().to_ascii_lowercase();
                if mode_lc != "rgb" {
                    return Err(format!(
                        "[CHECK] SeparateColor '{node_id}' mode '{mode_lc}' unsupported (only rgb in parity G32)"
                    ));
                }
                let (mesh, mut attributes) =
                    graph.eval_mesh_attributed(input, external, visiting, cache)?;
                let dom = geometry_set_ops::parse_domain(domain)
                    .map_err(|e| format!("[CHECK] SeparateColor '{node_id}': {e}"))?;
                let set = crate::core::model::geometry_set::GeometrySet::with_mesh(mesh.clone());
                let values = geometry_set_ops::evaluate_color_on_domain(
                    &set, "mesh", dom, color_field, 0,
                )
                .map_err(|e| format!("[CHECK] SeparateColor '{node_id}': {e}"))?;
                let rs: Vec<f64> = values.iter().map(|c| c[0]).collect();
                let gs: Vec<f64> = values.iter().map(|c| c[1]).collect();
                let bs: Vec<f64> = values.iter().map(|c| c[2]).collect();
                let als: Vec<f64> = values.iter().map(|c| c[3]).collect();
                attributes.set(
                    &mesh,
                    0,
                    NamedAttribute::new(dest_r.clone(), dom, AttributeStorage::Float(rs)),
                )?;
                attributes.set(
                    &mesh,
                    0,
                    NamedAttribute::new(dest_g.clone(), dom, AttributeStorage::Float(gs)),
                )?;
                attributes.set(
                    &mesh,
                    0,
                    NamedAttribute::new(dest_b.clone(), dom, AttributeStorage::Float(bs)),
                )?;
                attributes.set(
                    &mesh,
                    0,
                    NamedAttribute::new(dest_a.clone(), dom, AttributeStorage::Float(als)),
                )?;
                GeoValue::Attributed { mesh, attributes }
            })
}

pub(crate) fn eval_combine_color(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::CombineColor { input,
                dest_attribute,
                domain,
                red_field,
                green_field,
                blue_field,
                alpha_field, } = kind else { unreachable!() };
    Ok(    {
                let (mesh, mut attributes) =
                    graph.eval_mesh_attributed(input, external, visiting, cache)?;
                let dom = geometry_set_ops::parse_domain(domain)
                    .map_err(|e| format!("[CHECK] CombineColor '{node_id}': {e}"))?;
                let combined = ColorFieldExpr::CombineColor {
                    r: red_field.clone(),
                    g: green_field.clone(),
                    b: blue_field.clone(),
                    a: alpha_field
                        .clone()
                        .unwrap_or_else(|| Box::new(FieldExpr::Const { value: 1.0 })),
                };
                let set = crate::core::model::geometry_set::GeometrySet::with_mesh(mesh.clone());
                let values = geometry_set_ops::evaluate_color_on_domain(
                    &set, "mesh", dom, &combined, 0,
                )
                .map_err(|e| format!("[CHECK] CombineColor '{node_id}': {e}"))?;
                let colors: Vec<[f32; 4]> = values
                    .iter()
                    .map(|c| [c[0] as f32, c[1] as f32, c[2] as f32, c[3] as f32])
                    .collect();
                attributes.set(
                    &mesh,
                    0,
                    NamedAttribute::new(
                        dest_attribute.clone(),
                        dom,
                        AttributeStorage::Color(colors),
                    ),
                )?;
                GeoValue::Attributed { mesh, attributes }
            })
}

pub(crate) fn eval_separate_rotation(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::SeparateRotation { input,
                domain,
                rotation_field,
                dest_x,
                dest_y,
                dest_z, } = kind else { unreachable!() };
    Ok(    {
                let (mesh, mut attributes) =
                    graph.eval_mesh_attributed(input, external, visiting, cache)?;
                let dom = geometry_set_ops::parse_domain(domain)
                    .map_err(|e| format!("[CHECK] SeparateRotation '{node_id}': {e}"))?;
                let set = crate::core::model::geometry_set::GeometrySet::with_mesh(mesh.clone());
                let values = geometry_set_ops::evaluate_rotation_on_domain(
                    &set, "mesh", dom, rotation_field, 0,
                )
                .map_err(|e| format!("[CHECK] SeparateRotation '{node_id}': {e}"))?;
                let eulers: Vec<Vec3> = values.iter().map(|q| quat_to_euler_xyz(*q)).collect();
                let xs: Vec<f64> = eulers.iter().map(|v| v.x).collect();
                let ys: Vec<f64> = eulers.iter().map(|v| v.y).collect();
                let zs: Vec<f64> = eulers.iter().map(|v| v.z).collect();
                attributes.set(
                    &mesh,
                    0,
                    NamedAttribute::new(dest_x.clone(), dom, AttributeStorage::Float(xs)),
                )?;
                attributes.set(
                    &mesh,
                    0,
                    NamedAttribute::new(dest_y.clone(), dom, AttributeStorage::Float(ys)),
                )?;
                attributes.set(
                    &mesh,
                    0,
                    NamedAttribute::new(dest_z.clone(), dom, AttributeStorage::Float(zs)),
                )?;
                GeoValue::Attributed { mesh, attributes }
            })
}

pub(crate) fn eval_combine_rotation(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::CombineRotation { input,
                dest_attribute,
                domain,
                x_field,
                y_field,
                z_field, } = kind else { unreachable!() };
    Ok(    {
                let (mesh, mut attributes) =
                    graph.eval_mesh_attributed(input, external, visiting, cache)?;
                let dom = geometry_set_ops::parse_domain(domain)
                    .map_err(|e| format!("[CHECK] CombineRotation '{node_id}': {e}"))?;
                let combined = RotationFieldExpr::EulerToRotation {
                    euler: Box::new(VectorFieldExpr::CombineXYZ {
                        x: x_field.clone(),
                        y: y_field.clone(),
                        z: z_field.clone(),
                    }),
                };
                let set = crate::core::model::geometry_set::GeometrySet::with_mesh(mesh.clone());
                let values = geometry_set_ops::evaluate_rotation_on_domain(
                    &set, "mesh", dom, &combined, 0,
                )
                .map_err(|e| format!("[CHECK] CombineRotation '{node_id}': {e}"))?;
                attributes.set(
                    &mesh,
                    0,
                    NamedAttribute::new(
                        dest_attribute.clone(),
                        dom,
                        AttributeStorage::Quaternion(values),
                    ),
                )?;
                GeoValue::Attributed { mesh, attributes }
            })
}

pub(crate) fn eval_separate_scale(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::SeparateScale { input,
                domain,
                vector_field,
                dest_x,
                dest_y,
                dest_z, } = kind else { unreachable!() };
    Ok(    {
                let (mesh, mut attributes) =
                    graph.eval_mesh_attributed(input, external, visiting, cache)?;
                let dom = geometry_set_ops::parse_domain(domain)
                    .map_err(|e| format!("[CHECK] SeparateVector '{node_id}': {e}"))?;
                let set = crate::core::model::geometry_set::GeometrySet::with_mesh(mesh.clone());
                let values = geometry_set_ops::evaluate_vector_on_domain(
                    &set, "mesh", dom, vector_field, 0,
                )
                .map_err(|e| format!("[CHECK] SeparateVector '{node_id}': {e}"))?;
                let xs: Vec<f64> = values.iter().map(|v| v.x).collect();
                let ys: Vec<f64> = values.iter().map(|v| v.y).collect();
                let zs: Vec<f64> = values.iter().map(|v| v.z).collect();
                attributes.set(
                    &mesh,
                    0,
                    NamedAttribute::new(dest_x.clone(), dom, AttributeStorage::Float(xs)),
                )?;
                attributes.set(
                    &mesh,
                    0,
                    NamedAttribute::new(dest_y.clone(), dom, AttributeStorage::Float(ys)),
                )?;
                attributes.set(
                    &mesh,
                    0,
                    NamedAttribute::new(dest_z.clone(), dom, AttributeStorage::Float(zs)),
                )?;
                GeoValue::Attributed { mesh, attributes }
            })
}

pub(crate) fn eval_combine_scale(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::CombineScale { input,
                dest_attribute,
                domain,
                x_field,
                y_field,
                z_field, } = kind else { unreachable!() };
    Ok(    {
                let (mesh, mut attributes) =
                    graph.eval_mesh_attributed(input, external, visiting, cache)?;
                let dom = geometry_set_ops::parse_domain(domain)
                    .map_err(|e| format!("[CHECK] CombineVector '{node_id}': {e}"))?;
                let combined = VectorFieldExpr::CombineXYZ {
                    x: x_field.clone(),
                    y: y_field.clone(),
                    z: z_field.clone(),
                };
                let set = crate::core::model::geometry_set::GeometrySet::with_mesh(mesh.clone());
                let values = geometry_set_ops::evaluate_vector_on_domain(
                    &set, "mesh", dom, &combined, 0,
                )
                .map_err(|e| format!("[CHECK] CombineVector '{node_id}': {e}"))?;
                attributes.set(
                    &mesh,
                    0,
                    NamedAttribute::new(
                        dest_attribute.clone(),
                        dom,
                        AttributeStorage::Float3(values),
                    ),
                )?;
                GeoValue::Attributed { mesh, attributes }
            })
}
