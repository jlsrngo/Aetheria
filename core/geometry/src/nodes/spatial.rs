
use super::graph::GeometryNodeGraph;
use super::*;
use crate::core::attributes::{AttributeDomain, AttributeStorage, GeometryAttributes, NamedAttribute};
use crate::core::math::Vec3;
use crate::core::PolyMesh;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap, HashMap, HashSet};

fn mesh_input(
    graph: &GeometryNodeGraph,
    input: &str,
    node_id: &str,
    op: &str,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<PolyMesh, String> {
    GeometryNodeGraph::coerce_to_mesh(graph.eval_node(input, external, visiting, cache)?)
        .map_err(|e| format!("[CHECK] {op} '{node_id}': {e}"))
}

fn attributed(mesh: PolyMesh, name: &str, domain: AttributeDomain, storage: AttributeStorage) -> GeoValue {
    let mut attributes = GeometryAttributes::new();
    attributes.attributes.insert(
        name.to_string(),
        NamedAttribute::new(name, domain, storage.clone()),
    );
    let _ = storage;
    GeoValue::Attributed { mesh, attributes }
}

fn vertex_normals(mesh: &PolyMesh) -> Vec<Vec3> {
    let mut normals = vec![Vec3::ZERO; mesh.verts.len()];
    for f in &mesh.faces {
        if f.verts.len() < 3 {
            continue;
        }
        let p = |i: usize| mesh.verts[f.verts[i]];
        let n = (p(1) - p(0)).cross(p(2) - p(0));
        for &vi in &f.verts {
            normals[vi] += n;
        }
    }
    normals.iter().map(|n| n.normalized()).collect()
}

fn face_normal(mesh: &PolyMesh, fi: usize) -> Vec3 {
    let f = &mesh.faces[fi];
    if f.verts.len() < 3 {
        return Vec3::ZERO;
    }
    let p = |i: usize| mesh.verts[f.verts[i]];
    (p(1) - p(0)).cross(p(2) - p(0)).normalized()
}

pub(super) fn field_ctx(index: usize, count: usize, pos: Vec3, normal: Vec3) -> FieldContext {
    FieldContext {
        index,
        count,
        pos,
        normal,
        id: index as i64,
        scene_time_s: super::field::scene_time_scope(),
        ..Default::default()
    }
}

fn unique_edges(mesh: &PolyMesh) -> BTreeSet<(usize, usize)> {
    let mut edges = BTreeSet::new();
    for f in &mesh.faces {
        let k = f.verts.len();
        for i in 0..k {
            let a = f.verts[i];
            let b = f.verts[(i + 1) % k];
            if a != b {
                edges.insert((a.min(b), a.max(b)));
            }
        }
    }
    edges
}

pub fn raycast_mesh(
    mesh: &PolyMesh,
    origin: Vec3,
    direction: Vec3,
    max_distance: f64,
) -> Option<(f64, Vec3, usize)> {
    let dir = direction.normalized();
    if dir.len_sq() < 1e-24 {
        return None;
    }
    let mut best: Option<(f64, Vec3, usize)> = None;
    for fi in 0..mesh.faces.len() {
        for tri in mesh.triangulate_face(fi) {
            let (a, b, c) = (
                mesh.verts[tri[0] as usize],
                mesh.verts[tri[1] as usize],
                mesh.verts[tri[2] as usize],
            );
            let e1 = b - a;
            let e2 = c - a;
            let pv = dir.cross(e2);
            let det = e1.dot(pv);
            if det.abs() < 1e-14 {
                continue;
            }
            let inv = 1.0 / det;
            let tv = origin - a;
            let u = tv.dot(pv) * inv;
            if !(0.0..=1.0).contains(&u) {
                continue;
            }
            let qv = tv.cross(e1);
            let v = dir.dot(qv) * inv;
            if v < 0.0 || u + v > 1.0 {
                continue;
            }
            let t = e2.dot(qv) * inv;
            if t < 0.0 || t > max_distance {
                continue;
            }
            if best.is_none_or(|(bt, _, _)| t < bt) {
                best = Some((t, origin + dir * t, fi));
            }
        }
    }
    best
}

pub fn nearest_vertex_index(mesh: &PolyMesh, p: Vec3) -> Option<usize> {
    let mut best: Option<(f64, usize)> = None;
    for (i, v) in mesh.verts.iter().enumerate() {
        let d = (*v - p).len_sq();
        if best.is_none_or(|(bd, _)| d < bd) {
            best = Some((d, i));
        }
    }
    best.map(|(_, i)| i)
}

fn dot3(a: Vec3, b: Vec3) -> f64 {
    a.x * b.x + a.y * b.y + a.z * b.z
}

pub fn convex_hull_mesh(points_in: &[Vec3]) -> Result<PolyMesh, String> {
    let mut pts: Vec<Vec3> = Vec::new();
    let mut seen: HashSet<(u64, u64, u64)> = HashSet::new();
    for p in points_in {
        let key = (p.x.to_bits(), p.y.to_bits(), p.z.to_bits());
        if seen.insert(key) {
            pts.push(*p);
        }
    }
    if pts.len() < 4 {
        return Err("[CHECK] ConvexHull needs at least 4 distinct points".into());
    }
    let p0 = 0usize;
    let mut p1 = p0;
    let mut dmax = -1.0f64;
    for i in 0..pts.len() {
        let d = (pts[i] - pts[p0]).len_sq();
        if d > dmax {
            dmax = d;
            p1 = i;
        }
    }
    let axis = (pts[p1] - pts[p0]).normalized();
    let mut p2 = p0;
    dmax = -1.0;
    for i in 0..pts.len() {
        let d = (pts[i] - pts[p0]).cross(axis).len();
        if d > dmax {
            dmax = d;
            p2 = i;
        }
    }
    let nrm = (pts[p1] - pts[p0]).cross(pts[p2] - pts[p0]);
    let mut p3 = p0;
    dmax = -1.0;
    for i in 0..pts.len() {
        let d = (pts[i] - pts[p0]).dot(nrm).abs();
        if d > dmax {
            dmax = d;
            p3 = i;
        }
    }
    if dmax < 1e-12 {
        return Err("[CHECK] ConvexHull: points are coplanar".into());
    }
    let interior = (pts[p0] + pts[p1] + pts[p2] + pts[p3]) * 0.25;
    let mut faces: Vec<[usize; 3]> = Vec::new();
    let add_face = |faces: &mut Vec<[usize; 3]>, a: usize, b: usize, c: usize| {
        let n = (pts[b] - pts[a]).cross(pts[c] - pts[a]);
        if dot3(n, interior - pts[a]) > 0.0 {
            faces.push([a, c, b]);
        } else {
            faces.push([a, b, c]);
        }
    };
    add_face(&mut faces, p1, p2, p3);
    add_face(&mut faces, p0, p2, p3);
    add_face(&mut faces, p0, p1, p3);
    add_face(&mut faces, p0, p1, p2);
    let tetra: HashSet<usize> = [p0, p1, p2, p3].into_iter().collect();
    for (pi, p) in pts.iter().enumerate() {
        if tetra.contains(&pi) {
            continue;
        }
        let visible: Vec<usize> = faces
            .iter()
            .enumerate()
            .filter(|(_, f)| {
                let n = (pts[f[1]] - pts[f[0]]).cross(pts[f[2]] - pts[f[0]]);
                dot3(n, *p - pts[f[0]]) > 1e-12
            })
            .map(|(i, _)| i)
            .collect();
        if visible.is_empty() {
            continue;
        }
        let mut edge_count: HashMap<(usize, usize), usize> = HashMap::new();
        for &fi in &visible {
            let f = faces[fi];
            for e in [(f[0], f[1]), (f[1], f[2]), (f[2], f[0])] {
                *edge_count.entry((e.0.min(e.1), e.0.max(e.1))).or_insert(0) += 1;
            }
        }
        let horizon: Vec<(usize, usize)> = edge_count
            .into_iter()
            .filter(|(_, c)| *c == 1)
            .map(|(e, _)| e)
            .collect();
        let vis_set: HashSet<usize> = visible.into_iter().collect();
        faces = faces
            .into_iter()
            .enumerate()
            .filter(|(i, _)| !vis_set.contains(i))
            .map(|(_, f)| f)
            .collect();
        for (a, b) in horizon {
            add_face(&mut faces, b, a, pi);
        }
    }
    let mut used: Vec<usize> = Vec::new();
    let mut remap: HashMap<usize, usize> = HashMap::new();
    for f in &faces {
        for &vi in f {
            if !remap.contains_key(&vi) {
                remap.insert(vi, used.len());
                used.push(vi);
            }
        }
    }
    let mut out = PolyMesh::new();
    for &vi in &used {
        out.add_vert(pts[vi]);
    }
    for f in &faces {
        out.add_face(
            [remap[&f[0]], remap[&f[1]], remap[&f[2]]].as_slice(),
            0,
            None,
        );
    }
    out.materials.push(crate::core::Material::default());
    Ok(out)
}


pub(super) fn eval_geometry_proximity(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::GeometryProximity { mesh, target } = kind else { unreachable!() };
    let source = mesh_input(graph, mesh, node_id, "GeometryProximity", external, visiting, cache)?;
    let target_mesh = mesh_input(graph, target, node_id, "GeometryProximity", external, visiting, cache)?;
    let mut closest = Vec::with_capacity(source.verts.len());
    let mut distances = Vec::with_capacity(source.verts.len());
    for v in &source.verts {
        let (q, _) = crate::nodes::closest_point_on_mesh(&target_mesh, *v)
            .map_err(|e| format!("[CHECK] GeometryProximity '{node_id}': {e}"))?;
        closest.push(q);
        distances.push((*v - q).len());
    }
    let mut attributes = GeometryAttributes::new();
    attributes.attributes.insert(
        "closest_point".into(),
        NamedAttribute::new("closest_point", AttributeDomain::Point, AttributeStorage::Float3(closest)),
    );
    attributes.attributes.insert(
        "distance".into(),
        NamedAttribute::new("distance", AttributeDomain::Point, AttributeStorage::Float(distances)),
    );
    Ok(GeoValue::Attributed { mesh: source, attributes })
}

pub(super) fn eval_raycast(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::Raycast { mesh, origin, direction, max_distance } = kind else { unreachable!() };
    let m = mesh_input(graph, mesh, node_id, "Raycast", external, visiting, cache)?;
    let o = Vec3::new(origin[0], origin[1], origin[2]);
    let d = Vec3::new(direction[0], direction[1], direction[2]);
    let mut entries = BTreeMap::new();
    match raycast_mesh(&m, o, d, *max_distance) {
        Some((dist, point, fi)) => {
            entries.insert("hit".into(), GeoValue::Float(1.0));
            entries.insert("distance".into(), GeoValue::Float(dist));
            entries.insert("face_index".into(), GeoValue::Float(fi as f64));
            entries.insert("point".into(), GeoValue::Curve(vec![point]));
        }
        None => {
            entries.insert("hit".into(), GeoValue::Float(0.0));
            entries.insert("distance".into(), GeoValue::Float(*max_distance));
            entries.insert("face_index".into(), GeoValue::Float(-1.0));
            entries.insert("point".into(), GeoValue::Curve(Vec::new()));
        }
    }
    Ok(GeoValue::Bundle(entries))
}

pub(super) fn eval_index_of_nearest(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::IndexOfNearest { mesh, points } = kind else { unreachable!() };
    let m = mesh_input(graph, mesh, node_id, "IndexOfNearest", external, visiting, cache)?;
    let samples = match graph.eval_node(points, external, visiting, cache)? {
        GeoValue::Points(p) => p,
        _ => return Err(format!("[CHECK] IndexOfNearest '{node_id}' expected Points input")),
    };
    let out: Vec<GeoValue> = samples
        .iter()
        .map(|s| GeoValue::Float(nearest_vertex_index(&m, s.pos).map(|i| i as f64).unwrap_or(-1.0)))
        .collect();
    Ok(GeoValue::List(out))
}

pub(super) fn eval_sample_nearest_surface(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::SampleNearestSurface { mesh, position } = kind else { unreachable!() };
    let m = mesh_input(graph, mesh, node_id, "SampleNearestSurface", external, visiting, cache)?;
    let p = Vec3::new(position[0], position[1], position[2]);
    let (q, fi) = crate::nodes::closest_point_on_mesh(&m, p)
        .map_err(|e| format!("[CHECK] SampleNearestSurface '{node_id}': {e}"))?;
    let mut entries = BTreeMap::new();
    entries.insert("point".into(), GeoValue::Curve(vec![q]));
    entries.insert("face_index".into(), GeoValue::Float(fi as f64));
    entries.insert("distance".into(), GeoValue::Float((p - q).len()));
    Ok(GeoValue::Bundle(entries))
}

pub(super) fn eval_deform_curves_on_surface(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::DeformCurvesOnSurface { curve, surface } = kind else { unreachable!() };
    let surface_mesh = mesh_input(graph, surface, node_id, "DeformCurvesOnSurface", external, visiting, cache)?;
    let project = |p: Vec3| -> Result<Vec3, String> {
        Ok(crate::nodes::closest_point_on_mesh(&surface_mesh, p)
            .map_err(|e| format!("[CHECK] DeformCurvesOnSurface '{node_id}': {e}"))?
            .0)
    };
    match graph.eval_node(curve, external, visiting, cache)? {
        GeoValue::Curve(points) => {
            let mut out = Vec::with_capacity(points.len());
            for p in points {
                out.push(project(p)?);
            }
            Ok(GeoValue::Curve(out))
        }
        GeoValue::AttributedCurve { points, handles_left, handles_right, spline_type, attributes } => {
            let project_all = |pts: Vec<Vec3>| -> Result<Vec<Vec3>, String> {
                pts.into_iter().map(|p| project(p)).collect()
            };
            Ok(GeoValue::AttributedCurve {
                points: project_all(points)?,
                handles_left: project_all(handles_left)?,
                handles_right: project_all(handles_right)?,
                spline_type,
                attributes,
            })
        }
        _ => Err(format!("[CHECK] DeformCurvesOnSurface '{node_id}' expected Curve input")),
    }
}

fn tri_orthonormal_frame(a: Vec3, b: Vec3, c: Vec3) -> (Vec3, Vec3, Vec3) {
    let ab = b - a;
    let ac = c - a;
    let t = if ab.len_sq() > 1e-18 {
        ab.normalized()
    } else if ac.len_sq() > 1e-18 {
        ac.normalized()
    } else {
        Vec3::X
    };
    let n_raw = ab.cross(ac);
    let n = if n_raw.len_sq() > 1e-18 {
        n_raw.normalized()
    } else {
        let up = if t.z.abs() < 0.9 { Vec3::Z } else { Vec3::X };
        t.cross(up).normalized()
    };
    let bit = n.cross(t).normalized();
    (t, bit, n)
}

fn bary_on_tri(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> [f64; 3] {
    let v0 = b - a;
    let v1 = c - a;
    let v2 = p - a;
    let d00 = v0.dot(v0);
    let d01 = v0.dot(v1);
    let d11 = v1.dot(v1);
    let d20 = v2.dot(v0);
    let d21 = v2.dot(v1);
    let denom = d00 * d11 - d01 * d01;
    if denom.abs() < 1e-18 {
        return [1.0, 0.0, 0.0];
    }
    let v = (d11 * d20 - d01 * d21) / denom;
    let w = (d00 * d21 - d01 * d20) / denom;
    let u = 1.0 - v - w;
    [u.clamp(0.0, 1.0), v.clamp(0.0, 1.0), w.clamp(0.0, 1.0)]
}

pub fn deform_curve_on_surface_rest_frame(
    points: &[Vec3],
    rest_surface: &PolyMesh,
    deformed_surface: &PolyMesh,
) -> Result<Vec<Vec3>, String> {
    if points.is_empty() {
        return Ok(Vec::new());
    }
    if rest_surface.faces.len() != deformed_surface.faces.len() {
        return Err(format!(
            "[CHECK] DeformCurvesOnSurfaceRest: rest faces ({}) != deformed faces ({})",
            rest_surface.faces.len(),
            deformed_surface.faces.len()
        ));
    }
    let (rest_root, fi) = crate::nodes::closest_point_on_mesh(rest_surface, points[0])?;
    let rf = &rest_surface.faces[fi];
    let df = &deformed_surface.faces[fi];
    if rf.verts.len() < 3 || df.verts.len() != rf.verts.len() {
        return Err("[CHECK] DeformCurvesOnSurfaceRest: mismatched face vertex count".into());
    }
    let (mut best_tri, mut best_d2) = ([rf.verts[0], rf.verts[1], rf.verts[2]], f64::INFINITY);
    let mut best_tri_d = [df.verts[0], df.verts[1], df.verts[2]];
    for k in 1..rf.verts.len() - 1 {
        let rt = [rf.verts[0], rf.verts[k], rf.verts[k + 1]];
        let dt = [df.verts[0], df.verts[k], df.verts[k + 1]];
        let b = bary_on_tri(
            rest_root,
            rest_surface.verts[rt[0]],
            rest_surface.verts[rt[1]],
            rest_surface.verts[rt[2]],
        );
        let q = rest_surface.verts[rt[0]] * b[0]
            + rest_surface.verts[rt[1]] * b[1]
            + rest_surface.verts[rt[2]] * b[2];
        let d2 = (q - rest_root).len_sq();
        if d2 < best_d2 {
            best_d2 = d2;
            best_tri = rt;
            best_tri_d = dt;
        }
    }
    let b = bary_on_tri(
        rest_root,
        rest_surface.verts[best_tri[0]],
        rest_surface.verts[best_tri[1]],
        rest_surface.verts[best_tri[2]],
    );
    let bsum = (b[0] + b[1] + b[2]).max(1e-18);
    let b = [b[0] / bsum, b[1] / bsum, b[2] / bsum];
    let (t0, b0, n0) = tri_orthonormal_frame(
        rest_surface.verts[best_tri[0]],
        rest_surface.verts[best_tri[1]],
        rest_surface.verts[best_tri[2]],
    );
    let (t1, b1, n1) = tri_orthonormal_frame(
        deformed_surface.verts[best_tri_d[0]],
        deformed_surface.verts[best_tri_d[1]],
        deformed_surface.verts[best_tri_d[2]],
    );
    let def_root = deformed_surface.verts[best_tri_d[0]] * b[0]
        + deformed_surface.verts[best_tri_d[1]] * b[1]
        + deformed_surface.verts[best_tri_d[2]] * b[2];
    Ok(points
        .iter()
        .map(|&p| {
            let rel = p - rest_root;
            def_root + t1 * rel.dot(t0) + b1 * rel.dot(b0) + n1 * rel.dot(n0)
        })
        .collect())
}

pub(super) fn eval_deform_curves_on_surface_rest(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::DeformCurvesOnSurfaceRest {
        curve,
        rest_surface,
        deformed_surface,
    } = kind else {
        unreachable!()
    };
    let rest = mesh_input(graph, rest_surface, node_id, "DeformCurvesOnSurfaceRest", external, visiting, cache)?;
    let defm = mesh_input(graph, deformed_surface, node_id, "DeformCurvesOnSurfaceRest", external, visiting, cache)?;
    match graph.eval_node(curve, external, visiting, cache)? {
        GeoValue::Curve(points) => {
            let out = deform_curve_on_surface_rest_frame(&points, &rest, &defm)?;
            Ok(GeoValue::Curve(out))
        }
        GeoValue::AttributedCurve {
            points,
            handles_left,
            handles_right,
            spline_type,
            attributes,
        } => {
            if points.is_empty() {
                return Ok(GeoValue::AttributedCurve {
                    points,
                    handles_left,
                    handles_right,
                    spline_type,
                    attributes,
                });
            }
            let n = points.len();
            let mut combined = Vec::with_capacity(n + handles_left.len() + handles_right.len());
            combined.extend_from_slice(&points);
            combined.extend_from_slice(&handles_left);
            combined.extend_from_slice(&handles_right);
            let mapped = deform_curve_on_surface_rest_frame(&combined, &rest, &defm)?;
            let nl = handles_left.len();
            Ok(GeoValue::AttributedCurve {
                points: mapped[..n].to_vec(),
                handles_left: mapped[n..n + nl].to_vec(),
                handles_right: mapped[n + nl..].to_vec(),
                spline_type,
                attributes,
            })
        }
        _ => Err(format!(
            "[CHECK] DeformCurvesOnSurfaceRest '{node_id}' expected Curve input"
        )),
    }
}

pub(super) fn eval_image_source(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let _ = (graph, external, visiting, cache);
    let GeoNodeKind::ImageSource { name, width, height, depth, has_alpha, is_float, is_hdr, is_tiled } = kind else { unreachable!() };
    if *width == 0 || *height == 0 {
        return Err(format!("[CHECK] ImageSource '{node_id}': dimensions must be non-zero"));
    }
    Ok(GeoValue::Image(ImageInfoData {
        name: name.clone(),
        width: *width,
        height: *height,
        depth: *depth,
        has_alpha: *has_alpha,
        is_float: *is_float,
        is_hdr: *is_hdr,
        is_tiled: *is_tiled,
    }))
}

pub(super) fn eval_image_info(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::ImageInfo { image } = kind else { unreachable!() };
    let data = match graph.eval_node(image, external, visiting, cache)? {
        GeoValue::Image(d) => d,
        _ => return Err(format!("[CHECK] ImageInfo '{node_id}' expected Image input")),
    };
    let mut entries = BTreeMap::new();
    entries.insert(
        "size".into(),
        GeoValue::Curve(vec![Vec3::new(data.width as f64, data.height as f64, data.depth as f64)]),
    );
    entries.insert("alpha".into(), GeoValue::Float(if data.has_alpha { 1.0 } else { 0.0 }));
    entries.insert("is_float".into(), GeoValue::Float(if data.is_float { 1.0 } else { 0.0 }));
    entries.insert("is_hdr".into(), GeoValue::Float(if data.is_hdr { 1.0 } else { 0.0 }));
    entries.insert("is_tiled".into(), GeoValue::Float(if data.is_tiled { 1.0 } else { 0.0 }));
    entries.insert("udim_tile".into(), GeoValue::Float(0.0));
    Ok(GeoValue::Bundle(entries))
}

pub(super) fn eval_sample_uv_surface(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::SampleUvSurface { mesh, uv } = kind else { unreachable!() };
    let m = mesh_input(graph, mesh, node_id, "SampleUvSurface", external, visiting, cache)?;
    let target = [uv[0], uv[1]];
    let mut best: Option<(f64, Vec3)> = None;
    for fi in 0..m.faces.len() {
        let f = &m.faces[fi];
        for (ci, uvi) in f.uvs.iter().enumerate() {
            let d = (uvi[0] as f64 - target[0]).powi(2) + (uvi[1] as f64 - target[1]).powi(2);
            if best.is_none_or(|(bd, _)| d < bd) {
                best = Some((d, m.verts[f.verts[ci]]));
            }
        }
    }
    let (d, p) = best.ok_or_else(|| format!("[CHECK] SampleUvSurface '{node_id}': mesh has no UVs"))?;
    let mut entries = BTreeMap::new();
    entries.insert("point".into(), GeoValue::Curve(vec![p]));
    entries.insert("uv_distance".into(), GeoValue::Float(d.sqrt()));
    Ok(GeoValue::Bundle(entries))
}

pub(super) fn eval_accumulate_field(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::AccumulateField { mesh, field } = kind else { unreachable!() };
    let m = mesh_input(graph, mesh, node_id, "AccumulateField", external, visiting, cache)?;
    let normals = vertex_normals(&m);
    let mut acc = 0.0;
    let mut values = Vec::with_capacity(m.verts.len());
    for (i, p) in m.verts.iter().enumerate() {
        acc += field.eval(&field_ctx(i, m.verts.len(), *p, normals[i]));
        values.push(acc);
    }
    Ok(attributed(m, "accumulate", AttributeDomain::Point, AttributeStorage::Float(values)))
}

pub(super) fn eval_attribute_statistic(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::AttributeStatistic { mesh, attribute, statistic } = kind else { unreachable!() };
    let val = graph.eval_node(mesh, external, visiting, cache)?;
    let values: Vec<f64> = match &val {
        GeoValue::Attributed { attributes, .. } => match attributes.attributes.get(attribute) {
            Some(a) => match &a.storage {
                AttributeStorage::Float(v) => v.clone(),
                _ => return Err(format!("[CHECK] AttributeStatistic '{node_id}': attribute '{attribute}' is not Float")),
            },
            None => return Err(format!("[CHECK] AttributeStatistic '{node_id}': attribute '{attribute}' not found")),
        },
        _ => return Err(format!("[CHECK] AttributeStatistic '{node_id}' expected Attributed input")),
    };
    if values.is_empty() {
        return Err(format!("[CHECK] AttributeStatistic '{node_id}': empty attribute"));
    }
    let r = match statistic.as_str() {
        "min" => values.iter().cloned().fold(f64::INFINITY, f64::min),
        "max" => values.iter().cloned().fold(f64::NEG_INFINITY, f64::max),
        "sum" => values.iter().sum(),
        "mean" | "average" => values.iter().sum::<f64>() / values.len() as f64,
        _ => return Err(format!("[CHECK] AttributeStatistic '{node_id}': unknown statistic '{statistic}'")),
    };
    Ok(GeoValue::Float(r))
}

pub(super) fn eval_field_variance(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::FieldVariance { mesh, field } = kind else { unreachable!() };
    let m = mesh_input(graph, mesh, node_id, "FieldVariance", external, visiting, cache)?;
    if m.verts.is_empty() {
        return Err(format!("[CHECK] FieldVariance '{node_id}': empty mesh"));
    }
    let normals = vertex_normals(&m);
    let values: Vec<f64> = m
        .verts
        .iter()
        .enumerate()
        .map(|(i, p)| field.eval(&field_ctx(i, m.verts.len(), *p, normals[i])))
        .collect();
    let mean = values.iter().sum::<f64>() / values.len() as f64;
    let var = values.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / values.len() as f64;
    Ok(GeoValue::Float(var))
}

pub(super) fn eval_capture_attribute(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::CaptureAttribute { mesh, field, domain, name } = kind else { unreachable!() };
    let temp = GeoNodeKind::StoreNamedAttribute {
        input: mesh.clone(),
        name: name.clone(),
        domain: domain.clone(),
        value_field: field.clone(),
    };
    super::eval_attribute::eval_store_named_attribute(graph, node_id, &temp, external, visiting, cache)
}

pub(super) fn eval_domain_size(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::DomainSize { mesh, domain } = kind else { unreachable!() };
    let m = mesh_input(graph, mesh, node_id, "DomainSize", external, visiting, cache)?;
    let n = match domain.as_str() {
        "point" => m.verts.len(),
        "face" => m.faces.len(),
        "edge" => unique_edges(&m).len(),
        "corner" => m.faces.iter().map(|f| f.verts.len()).sum::<usize>(),
        _ => return Err(format!("[CHECK] DomainSize '{node_id}': unknown domain '{domain}'")),
    };
    Ok(GeoValue::Float(n as f64))
}

pub(super) fn eval_get_attribute_names(
    graph: &GeometryNodeGraph,
    _node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::GetAttributeNames { mesh } = kind else { unreachable!() };
    let val = graph.eval_node(mesh, external, visiting, cache)?;
    let mut entries = BTreeMap::new();
    if let GeoValue::Attributed { attributes, .. } = &val {
        for (i, name) in attributes.attributes.keys().enumerate() {
            entries.insert(name.clone(), GeoValue::Float(i as f64));
        }
    }
    Ok(GeoValue::Bundle(entries))
}

pub(super) fn eval_sort_elements(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::SortElements { mesh, field, descending } = kind else { unreachable!() };
    let mut m = mesh_input(graph, mesh, node_id, "SortElements", external, visiting, cache)?;
    let normals = vertex_normals(&m);
    let mut order: Vec<usize> = (0..m.verts.len()).collect();
    let values: Vec<f64> = m
        .verts
        .iter()
        .enumerate()
        .map(|(i, p)| field.eval(&field_ctx(i, m.verts.len(), *p, normals[i])))
        .collect();
    order.sort_by(|&a, &b| {
        if *descending {
            values[b].total_cmp(&values[a])
        } else {
            values[a].total_cmp(&values[b])
        }
    });
    let mut remap = vec![0usize; m.verts.len()];
    let mut new_verts = Vec::with_capacity(m.verts.len());
    for (new_idx, &old) in order.iter().enumerate() {
        remap[old] = new_idx;
        new_verts.push(m.verts[old]);
    }
    m.verts = new_verts;
    m.faces.retain_mut(|f| {
        for v in f.verts.iter_mut() {
            *v = remap[*v];
        }
        let mut uniq: Vec<usize> = Vec::new();
        for &v in &f.verts {
            if !uniq.contains(&v) {
                uniq.push(v);
            }
        }
        uniq.len() >= 3
    });
    Ok(GeoValue::Mesh(m))
}

pub(super) fn eval_split_to_instances(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::SplitToInstances { mesh, selection_field } = kind else { unreachable!() };
    let m = mesh_input(graph, mesh, node_id, "SplitToInstances", external, visiting, cache)?;
    let normals = vertex_normals(&m);
    let mut instances = Vec::new();
    for (fi, f) in m.faces.iter().enumerate() {
        let centroid: Vec3 = f.verts.iter().map(|&vi| m.verts[vi]).fold(Vec3::ZERO, |a, b| a + b)
            / f.verts.len().max(1) as f64;
        let selected = match selection_field {
            Some(field) => {
                let n = face_normal(&m, fi);
                field.eval(&field_ctx(fi, m.faces.len(), centroid, n)) > 0.5
            }
            None => true,
        };
        if !selected {
            continue;
        }
        let mut face_mesh = PolyMesh::new();
        face_mesh.materials = m.materials.clone();
        let idxs: Vec<usize> = f.verts.iter().map(|&vi| face_mesh.add_vert(m.verts[vi])).collect();
        let nf = face_mesh.add_face(idxs.as_slice(), 0, None);
        face_mesh.faces[nf].mat_id = f.mat_id;
        face_mesh.faces[nf].uvs = f.uvs.clone();
        instances.push(GeoInstance {
            mesh: face_mesh,
            pos: centroid,
            normal: face_normal(&m, fi),
            yaw_rad: 0.0,
            rot_deg: [0.0; 3],
            scale: Vec3::new(1.0, 1.0, 1.0),
        });
    }
    let _ = normals;
    Ok(GeoValue::Instances(instances))
}

pub(super) fn eval_instances_to_points(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::InstancesToPoints { instances } = kind else { unreachable!() };
    let list = match graph.eval_node(instances, external, visiting, cache)? {
        GeoValue::Instances(l) => l,
        _ => return Err(format!("[CHECK] InstancesToPoints '{node_id}' expected Instances input")),
    };
    Ok(GeoValue::Points(
        list.iter()
            .map(|inst| PointSample { pos: inst.pos, normal: inst.normal, yaw_rad: inst.yaw_rad })
            .collect(),
    ))
}

fn instances_input(
    graph: &GeometryNodeGraph,
    input_id: &str,
    node_id: &str,
    op_name: &str,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<Vec<GeoInstance>, String> {
    match graph.eval_node(input_id, external, visiting, cache)? {
        GeoValue::Instances(l) => Ok(l),
        _ => Err(format!("[CHECK] {op_name} '{node_id}' expected Instances input")),
    }
}

pub(super) fn eval_set_instance_transform(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::SetInstanceTransform { instances, translate, rotate_yaw_deg, scale } = kind else { unreachable!() };
    let mut list = instances_input(graph, instances, node_id, "SetInstanceTransform", external, visiting, cache)?;
    let t = Vec3::new(translate[0], translate[1], translate[2]);
    let s = Vec3::new(scale[0], scale[1], scale[2]);
    for inst in &mut list {
        inst.pos += t;
        inst.yaw_rad += rotate_yaw_deg.to_radians();
        inst.scale = Vec3::new(inst.scale.x * s.x, inst.scale.y * s.y, inst.scale.z * s.z);
    }
    Ok(GeoValue::Instances(list))
}

pub(super) fn eval_translate_instances(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::TranslateInstances { instances, translation, local_space } = kind else { unreachable!() };
    let mut list = instances_input(graph, instances, node_id, "TranslateInstances", external, visiting, cache)?;
    let t = Vec3::new(translation[0], translation[1], translation[2]);
    for inst in &mut list {
        let delta = if *local_space {
            let (s, c) = inst.yaw_rad.sin_cos();
            let scaled = Vec3::new(t.x * inst.scale.x, t.y * inst.scale.y, t.z * inst.scale.z);
            Vec3::new(c * scaled.x - s * scaled.y, s * scaled.x + c * scaled.y, scaled.z)
        } else {
            t
        };
        inst.pos += delta;
    }
    Ok(GeoValue::Instances(list))
}

pub(super) fn eval_rotate_instances(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::RotateInstances { instances, rotation_deg, local_space } = kind else { unreachable!() };
    let mut list = instances_input(graph, instances, node_id, "RotateInstances", external, visiting, cache)?;
    let (rx, ry, rz) = (rotation_deg[0], rotation_deg[1], rotation_deg[2]);
    let has_xy = rx.abs() > 1e-12 || ry.abs() > 1e-12;
    for inst in &mut list {
        if has_xy {
            inst.rot_deg[0] += rx;
            inst.rot_deg[1] += ry;
            inst.rot_deg[2] += rz;
        } else {
            inst.yaw_rad += rz.to_radians();
        }
        if !*local_space {
            inst.pos = super::graph::rotate_euler_xyz(inst.pos, *rotation_deg);
        }
    }
    Ok(GeoValue::Instances(list))
}

pub(super) fn eval_scale_instances(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::ScaleInstances { instances, scale, center, local_space } = kind else { unreachable!() };
    let mut list = instances_input(graph, instances, node_id, "ScaleInstances", external, visiting, cache)?;
    let s = Vec3::new(scale[0], scale[1], scale[2]);
    let c = Vec3::new(center[0], center[1], center[2]);
    for inst in &mut list {
        inst.scale = Vec3::new(inst.scale.x * s.x, inst.scale.y * s.y, inst.scale.z * s.z);
        if !*local_space {
            let d = inst.pos - c;
            inst.pos = c + Vec3::new(d.x * s.x, d.y * s.y, d.z * s.z);
        }
    }
    Ok(GeoValue::Instances(list))
}

#[path = "spatial_ops.rs"]
mod spatial_ops;
pub use self::spatial_ops::*;

