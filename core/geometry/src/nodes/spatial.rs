//! Spatial queries, statistics, instances, mesh topology/clustering and
//! curve operators (kernel K-SIM18): implementations behind the
//! `GeoNodeKind` spatial family. Dispatch stays in `graph.rs`.
//!
//! Semantics notes (documented deviations from Blender's field-centric
//! nodes, forced by the GeoValue substrate):
//! - Geometry Proximity bakes closest-point/distance into point
//!   attributes instead of a live field.
//! - ForEach-style field nodes (Accumulate/Statistic/Variance) evaluate
//!   over the point domain (face/corner selection where noted).
//! - Get Attribute Names returns a Bundle keyed by attribute name.
//! - Dual Mesh / Edge Paths to Curves / Mesh Bevel node /
//!   UV Pack & Tangent nodes are deferred (UV kernel exists in
//!   `core::surface::uv`; node wrappers pending their read APIs).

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

/// Möller–Trumbore raycast over triangulated faces.
/// Returns `(distance, hit_point, face_index)`.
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

/// Index of the nearest vertex to `p` (ties → lowest index).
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

/// Incremental (beneath-beyond) 3D convex hull. Returns a closed,
/// outward-oriented triangle mesh over the extreme input points.
pub fn convex_hull_mesh(points_in: &[Vec3]) -> Result<PolyMesh, String> {
    // Dedupe exact points.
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
    // Initial tetrahedron: farthest-point seeding.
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
    let mut add_face = |faces: &mut Vec<[usize; 3]>, a: usize, b: usize, c: usize| {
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
        // Horizon edges: undirected edges belonging to exactly one visible face.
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
    // Remap to used vertices only.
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

// ---------- eval arms ----------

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

/// Deform Curves on Surface (Blender `node_geo_deform_curves_on_surface`;
/// scoped analogue): Blender transfers curves by surface UV attachment
/// + rest-position frames between original/evaluated surface meshes;
/// this graph value model carries no surface attachment, so each
/// point/handle is projected to its closest surface point instead.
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
    // Vector output: single-point Curve carries the (w, h, depth) vector,
    // following the SampleNearestSurface point-output precedent.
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
    // Statistics read from an Attributed value when available.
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
    node_id: &str,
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

pub(super) fn eval_set_instance_transform(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::SetInstanceTransform { instances, translate, rotate_yaw_deg, scale } = kind else { unreachable!() };
    let mut list = match graph.eval_node(instances, external, visiting, cache)? {
        GeoValue::Instances(l) => l,
        _ => return Err(format!("[CHECK] SetInstanceTransform '{node_id}' expected Instances input")),
    };
    let t = Vec3::new(translate[0], translate[1], translate[2]);
    let s = Vec3::new(scale[0], scale[1], scale[2]);
    for inst in &mut list {
        inst.pos += t;
        inst.yaw_rad += rotate_yaw_deg.to_radians();
        inst.scale = Vec3::new(inst.scale.x * s.x, inst.scale.y * s.y, inst.scale.z * s.z);
    }
    Ok(GeoValue::Instances(list))
}

pub(super) fn eval_bounding_box(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::BoundingBox { mesh } = kind else { unreachable!() };
    let m = mesh_input(graph, mesh, node_id, "BoundingBox", external, visiting, cache)?;
    let (mut min, mut max) = (Vec3::splat(f64::INFINITY), Vec3::splat(f64::NEG_INFINITY));
    for v in &m.verts {
        min = min.min(*v);
        max = max.max(*v);
    }
    if !min.x.is_finite() {
        return Err(format!("[CHECK] BoundingBox '{node_id}': empty mesh has no bounds"));
    }
    let size = max - min;
    let mut bx = crate::core::model::primitives::make_box(size.x.max(1e-9), size.y.max(1e-9), size.z.max(1e-9), 0);
    let center = (min + max) * 0.5;
    for v in &mut bx.verts {
        *v += center;
    }
    Ok(GeoValue::Mesh(bx))
}

pub(super) fn eval_convex_hull(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::ConvexHull { mesh } = kind else { unreachable!() };
    let m = mesh_input(graph, mesh, node_id, "ConvexHull", external, visiting, cache)?;
    Ok(GeoValue::Mesh(convex_hull_mesh(&m.verts)?))
}

/// 2D Delaunay triangulation (Bowyer-Watson) over the XY projection
/// of the input points; z is carried from first occurrence. Exact
/// XY duplicates collapse to the first point. Scoped analogue of
/// Blender's Delaunay Triangulation node (mesh output; the CDT
/// constrained-inputs and Triangle Indices field outputs are not
/// carried). Co-circular configurations resolve by insertion order.
pub fn delaunay_2d_mesh(points_in: &[Vec3]) -> Result<PolyMesh, String> {
    let mut pts: Vec<Vec3> = Vec::new();
    let mut seen: HashSet<(u64, u64)> = HashSet::new();
    for p in points_in {
        let key = (p.x.to_bits(), p.y.to_bits());
        if seen.insert(key) {
            pts.push(*p);
        }
    }
    if pts.len() < 3 {
        return Err("[CHECK] Delaunay2D needs at least 3 distinct points".into());
    }
    let (mut minx, mut miny, mut maxx, mut maxy) = (f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
    for p in &pts {
        minx = minx.min(p.x); maxy = maxy.max(p.y); miny = miny.min(p.y); maxx = maxx.max(p.x);
    }
    let cx = (minx + maxx) * 0.5;
    let cy = (miny + maxy) * 0.5;
    let d = ((maxx - minx).max(maxy - miny)).max(1e-12);
    let n = pts.len();
    let mut all: Vec<(f64, f64)> = pts.iter().map(|p| (p.x, p.y)).collect();
    all.push((cx - 20.0 * d, cy - 10.0 * d));
    all.push((cx + 20.0 * d, cy - 10.0 * d));
    all.push((cx, cy + 20.0 * d));
    let orient = |a: usize, b: usize, c: usize, all: &[(f64, f64)]| -> f64 {
        let (ax, ay) = all[a]; let (bx, by) = all[b]; let (ccx, ccy) = all[c];
        (bx - ax) * (ccy - ay) - (by - ay) * (ccx - ax)
    };
    let in_circle = |a0: usize, b0: usize, c0: usize, d0: usize, all: &[(f64, f64)]| -> bool {
        let (mut a, mut b, mut c) = (a0, b0, c0);
        let o = orient(a, b, c, all);
        if o < 0.0 { std::mem::swap(&mut b, &mut c); } else if o == 0.0 { return false; }
        let (dx, dy) = all[d0];
        let row = |i: usize| {
            let (x, y) = all[i];
            let (rx, ry) = (x - dx, y - dy);
            [rx, ry, rx * rx + ry * ry]
        };
        let (ra, rb, rc) = (row(a), row(b), row(c));
        let det = ra[0] * (rb[1] * rc[2] - rb[2] * rc[1])
            - ra[1] * (rb[0] * rc[2] - rb[2] * rc[0])
            + ra[2] * (rb[0] * rc[1] - rb[1] * rc[0]);
        det > 0.0
    };
    let mut tris: Vec<[usize; 3]> = vec![[n, n + 1, n + 2]];
    for pi in 0..n {
        let mut bad: Vec<usize> = Vec::new();
        for (ti, t) in tris.iter().enumerate() {
            if in_circle(t[0], t[1], t[2], pi, &all) { bad.push(ti); }
        }
        let mut edge_count: std::collections::BTreeMap<(usize, usize), usize> = std::collections::BTreeMap::new();
        for &ti in &bad {
            let t = tris[ti];
            for e in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                let key = if e.0 < e.1 { e } else { (e.1, e.0) };
                *edge_count.entry(key).or_insert(0) += 1;
            }
        }
        let mut keep: Vec<bool> = vec![true; tris.len()];
        for &ti in &bad { keep[ti] = false; }
        tris = tris.into_iter().zip(keep).filter(|(_, k)| *k).map(|(t, _)| t).collect();
        for (&(u, v), &cnt) in &edge_count {
            if cnt == 1 {
                let o = orient(u, v, pi, &all);
                if o > 0.0 { tris.push([u, v, pi]); } else if o < 0.0 { tris.push([v, u, pi]); }
            }
        }
    }
    let mut out = PolyMesh::new();
    for p in &pts { out.add_vert(*p); }
    for t in tris {
        if t.iter().any(|&i| i >= n) { continue; }
        let o = orient(t[0], t[1], t[2], &all);
        if o > 0.0 {
            out.add_face(smallvec::smallvec![t[0], t[1], t[2]], 1, None);
        } else if o < 0.0 {
            out.add_face(smallvec::smallvec![t[0], t[2], t[1]], 1, None);
        }
    }
    if out.faces.is_empty() {
        return Err("[CHECK] Delaunay2D: points are collinear".into());
    }
    Ok(out)
}

pub(super) fn eval_delaunay_2d(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::Delaunay2D { mesh } = kind else { unreachable!() };
    let m = mesh_input(graph, mesh, node_id, "Delaunay2D", external, visiting, cache)?;
    Ok(GeoValue::Mesh(delaunay_2d_mesh(&m.verts)?))
}

pub(super) fn eval_triangulate(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::Triangulate { mesh } = kind else { unreachable!() };
    let m = mesh_input(graph, mesh, node_id, "Triangulate", external, visiting, cache)?;
    let mut out = PolyMesh::new();
    out.verts = m.verts.clone();
    out.materials = m.materials.clone();
    for fi in 0..m.faces.len() {
        for tri in m.triangulate_face(fi) {
            let nf = out.add_face(tri.as_slice(), 0, None);
            out.faces[nf].mat_id = m.faces[fi].mat_id;
        }
    }
    Ok(GeoValue::Mesh(out))
}

pub(super) fn eval_merge_by_distance(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::MergeByDistance { mesh, distance } = kind else { unreachable!() };
    let mut m = mesh_input(graph, mesh, node_id, "MergeByDistance", external, visiting, cache)?;
    let d = (*distance).max(0.0);
    let mut remap = vec![0usize; m.verts.len()];
    let mut verts: Vec<Vec3> = Vec::new();
    let mut key_map: HashMap<(i64, i64, i64), usize> = HashMap::new();
    for (i, v) in m.verts.iter().enumerate() {
        let key = if d > 0.0 {
            (
                (v.x / d).round() as i64,
                (v.y / d).round() as i64,
                (v.z / d).round() as i64,
            )
        } else {
            (v.x.to_bits() as i64, v.y.to_bits() as i64, v.z.to_bits() as i64)
        };
        if let Some(&ni) = key_map.get(&key) {
            remap[i] = ni;
        } else {
            remap[i] = verts.len();
            key_map.insert(key, verts.len());
            verts.push(*v);
        }
    }
    m.verts = verts;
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

pub(super) fn eval_scale_elements(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::ScaleElements { mesh, scale } = kind else { unreachable!() };
    let mut m = mesh_input(graph, mesh, node_id, "ScaleElements", external, visiting, cache)?;
    if m.verts.is_empty() {
        return Ok(GeoValue::Mesh(m));
    }
    let c: Vec3 = m.verts.iter().copied().fold(Vec3::ZERO, |a, b| a + b) / m.verts.len() as f64;
    for v in &mut m.verts {
        *v = c + (*v - c) * *scale;
    }
    if *scale < 0.0 {
        for f in &mut m.faces {
            f.verts.reverse();
        }
    }
    Ok(GeoValue::Mesh(m))
}

pub(super) fn eval_flip_faces(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::FlipFaces { mesh } = kind else { unreachable!() };
    let mut m = mesh_input(graph, mesh, node_id, "FlipFaces", external, visiting, cache)?;
    for f in &mut m.faces {
        f.verts.reverse();
        if !f.uvs.is_empty() {
            f.uvs.reverse();
        }
    }
    Ok(GeoValue::Mesh(m))
}

pub(super) fn eval_separate_geometry(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::SeparateGeometry { mesh, selection_field } = kind else { unreachable!() };
    let m = mesh_input(graph, mesh, node_id, "SeparateGeometry", external, visiting, cache)?;
    let mut selected = PolyMesh::new();
    let mut rest = PolyMesh::new();
    selected.verts = m.verts.clone();
    rest.verts = m.verts.clone();
    selected.materials = m.materials.clone();
    rest.materials = m.materials.clone();
    for fi in 0..m.faces.len() {
        let f = &m.faces[fi];
        let centroid: Vec3 = f.verts.iter().map(|&vi| m.verts[vi]).fold(Vec3::ZERO, |a, b| a + b)
            / f.verts.len().max(1) as f64;
        let sel = selection_field.eval(&field_ctx(fi, m.faces.len(), centroid, face_normal(&m, fi))) > 0.5;
        let dst = if sel { &mut selected } else { &mut rest };
        let nf = dst.add_face(f.verts.as_slice(), 0, None);
        dst.faces[nf].mat_id = f.mat_id;
        dst.faces[nf].uvs = f.uvs.clone();
    }
    let mut entries = BTreeMap::new();
    entries.insert("selection".into(), GeoValue::Mesh(selected));
    entries.insert("rest".into(), GeoValue::Mesh(rest));
    Ok(GeoValue::Bundle(entries))
}

pub(super) fn eval_duplicate_elements(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::DuplicateElements { mesh, copies, offset } = kind else { unreachable!() };
    let m = mesh_input(graph, mesh, node_id, "DuplicateElements", external, visiting, cache)?;
    let mut out = m.clone();
    let off = Vec3::new(offset[0], offset[1], offset[2]);
    for c in 1..=(*copies).min(16) {
        let delta = off * c as f64;
        let voff = out.verts.len();
        for v in &m.verts {
            out.verts.push(*v + delta);
        }
        for f in &m.faces {
            let verts: SmallVecAlias = f.verts.iter().map(|&v| v + voff).collect();
            let nf = out.add_face(verts.as_slice(), 0, None);
            out.faces[nf].mat_id = f.mat_id;
            out.faces[nf].uvs = f.uvs.clone();
        }
    }
    Ok(GeoValue::Mesh(out))
}

type SmallVecAlias = smallvec::SmallVec<[usize; 4]>;

fn cluster_ids(mesh: &PolyMesh, pairs: &[(usize, usize)]) -> Vec<i64> {
    let n = mesh.verts.len();
    let mut parent: Vec<usize> = (0..n).collect();
    fn find(p: &mut Vec<usize>, mut x: usize) -> usize {
        while p[x] != x {
            p[x] = p[p[x]];
            x = p[x];
        }
        x
    }
    for &(a, b) in pairs {
        let (ra, rb) = (find(&mut parent, a), find(&mut parent, b));
        if ra != rb {
            parent[ra] = rb;
        }
    }
    let mut labels: HashMap<usize, i64> = HashMap::new();
    let mut next = 0i64;
    (0..n)
        .map(|i| {
            let r = find(&mut parent, i);
            *labels.entry(r).or_insert_with(|| {
                let v = next;
                next += 1;
                v
            })
        })
        .collect()
}

pub(super) fn eval_cluster_by_connected(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::ClusterByConnected { mesh } = kind else { unreachable!() };
    let m = mesh_input(graph, mesh, node_id, "ClusterByConnected", external, visiting, cache)?;
    let pairs: Vec<(usize, usize)> = unique_edges(&m).into_iter().collect();
    let ids = cluster_ids(&m, &pairs); Ok(attributed(m, "cluster_id", AttributeDomain::Point, AttributeStorage::Int(ids)))
}

pub(super) fn eval_cluster_by_distance(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::ClusterByDistance { mesh, distance } = kind else { unreachable!() };
    let m = mesh_input(graph, mesh, node_id, "ClusterByDistance", external, visiting, cache)?;
    if m.verts.len() > 4096 {
        return Err(format!("[CHECK] ClusterByDistance '{node_id}': mesh too large ({} verts > 4096)", m.verts.len()));
    }
    let d2 = (*distance).max(0.0).powi(2);
    let mut pairs = Vec::new();
    for i in 0..m.verts.len() {
        for j in i + 1..m.verts.len() {
            if (m.verts[i] - m.verts[j]).len_sq() <= d2 {
                pairs.push((i, j));
            }
        }
    }
    let ids = cluster_ids(&m, &pairs); Ok(attributed(m, "cluster_id", AttributeDomain::Point, AttributeStorage::Int(ids)))
}

pub(super) fn eval_shortest_edge_paths(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::ShortestEdgePaths { mesh, sources } = kind else { unreachable!() };
    let m = mesh_input(graph, mesh, node_id, "ShortestEdgePaths", external, visiting, cache)?;
    let n = m.verts.len();
    let mut adj: Vec<Vec<(usize, f64)>> = vec![Vec::new(); n];
    for (a, b) in unique_edges(&m) {
        let w = (m.verts[a] - m.verts[b]).len();
        adj[a].push((b, w));
        adj[b].push((a, w));
    }
    let mut dist = vec![f64::INFINITY; n];
    let mut heap: BinaryHeap<(std::cmp::Reverse<ordered_f64>, usize)> = BinaryHeap::new();
    for &s in sources {
        if s < n {
            dist[s] = 0.0;
            heap.push((std::cmp::Reverse(ordered_f64(0.0)), s));
        }
    }
    while let Some((std::cmp::Reverse(ordered_f64(d)), u)) = heap.pop() {
        if d > dist[u] {
            continue;
        }
        for &(v, w) in &adj[u] {
            let nd = d + w;
            if nd < dist[v] {
                dist[v] = nd;
                heap.push((std::cmp::Reverse(ordered_f64(nd)), v));
            }
        }
    }
    Ok(attributed(m, "path_length", AttributeDomain::Point, AttributeStorage::Float(dist)))
}

#[derive(Clone, Copy, PartialEq)]
struct ordered_f64(f64);
impl Eq for ordered_f64 {}
impl PartialOrd for ordered_f64 {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for ordered_f64 {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.0.total_cmp(&other.0)
    }
}

pub(super) fn eval_construct_curves(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::ConstructCurves { points } = kind else { unreachable!() };
    match graph.eval_node(points, external, visiting, cache)? {
        GeoValue::Points(samples) => Ok(GeoValue::Curve(samples.iter().map(|s| s.pos).collect())),
        _ => Err(format!("[CHECK] ConstructCurves '{node_id}' expected Points input")),
    }
}

pub(super) fn eval_sample_curve(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::SampleCurve { curve, factor } = kind else { unreachable!() };
    let pts = GeometryNodeGraph::curve_points_of(graph.eval_node(curve, external, visiting, cache)?)
        .map_err(|e| format!("[CHECK] SampleCurve '{node_id}': {e}"))?;
    if pts.len() < 2 {
        return Ok(GeoValue::Points(Vec::new()));
    }
    let f = factor.clamp(0.0, 1.0);
    let total: f64 = pts.windows(2).map(|w| (w[1] - w[0]).len()).sum();
    let target = total * f;
    let mut acc = 0.0;
    let mut pos = pts[pts.len() - 1];
    for w in pts.windows(2) {
        let seg = (w[1] - w[0]).len();
        if acc + seg >= target && seg > 1e-30 {
            pos = w[0] + (w[1] - w[0]) * ((target - acc) / seg);
            break;
        }
        acc += seg;
    }
    Ok(GeoValue::Points(vec![PointSample { pos, normal: Vec3::Z, yaw_rad: 0.0 }]))
}

pub(super) fn eval_curve_length(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::CurveLength { curve } = kind else { unreachable!() };
    let pts = GeometryNodeGraph::curve_points_of(graph.eval_node(curve, external, visiting, cache)?)
        .map_err(|e| format!("[CHECK] CurveLength '{node_id}': {e}"))?;
    Ok(GeoValue::Float(pts.windows(2).map(|w| (w[1] - w[0]).len()).sum()))
}

/// Float-coerced snapshot of a curve's named attributes, shared into
/// field contexts at Set* evaluation sites (`NamedFloatAttribute`).
pub(super) fn named_float_attribute_map(
    attrs: &GeometryAttributes,
) -> std::sync::Arc<std::collections::BTreeMap<String, Vec<f64>>> {
    fn coerce(storage: &AttributeStorage) -> Option<Vec<f64>> {
        match storage {
            AttributeStorage::Float(v) => Some(v.clone()),
            AttributeStorage::Int(v) => Some(v.iter().map(|&x| x as f64).collect()),
            AttributeStorage::Bool(v) => Some(v.iter().map(|&b| if b { 1.0 } else { 0.0 }).collect()),
            AttributeStorage::Single(inner) => coerce(inner),
            _ => None,
        }
    }
    let mut map = std::collections::BTreeMap::new();
    for (name, attr) in &attrs.attributes {
        if let Some(values) = coerce(&attr.storage) {
            map.insert(name.clone(), values);
        }
    }
    std::sync::Arc::new(map)
}

/// Reads a numeric curve attribute at index `i` (Single/first broadcast),
/// for populating NURBS field contexts from stored attributes.
fn curve_attr_f64(attrs: &GeometryAttributes, name: &str, i: usize) -> Option<f64> {
    let a = attrs.get(name)?;
    let pick = |v: &[f64]| v.get(i).copied().or_else(|| v.first().copied());
    let pick_i = |v: &[i64]| {
        v.get(i)
            .copied()
            .or_else(|| v.first().copied())
            .map(|x| x as f64)
    };
    match &a.storage {
        AttributeStorage::Bool(v) => v
            .get(i)
            .copied()
            .or_else(|| v.first().copied())
            .map(|b| if b { 1.0 } else { 0.0 }),
        AttributeStorage::Float(v) => pick(v),
        AttributeStorage::Int(v) => pick_i(v),
        AttributeStorage::Single(inner) => match &**inner {
            AttributeStorage::Float(v) => v.first().copied(),
            AttributeStorage::Int(v) => v.first().map(|&x| x as f64),
            _ => None,
        },
        _ => None,
    }
}

/// Shared curve-input extraction for the Set* curve attribute nodes.
fn curve_parts(
    graph: &GeometryNodeGraph,
    curve_id: &str,
    node_id: &str,
    name: &str,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<(Vec<Vec3>, Vec<Vec3>, Vec<Vec3>, CurveSplineType, GeometryAttributes), String> {
    match graph.eval_node(curve_id, external, visiting, cache)? {
        GeoValue::Curve(pts) => {
            let h = pts.clone();
            Ok((pts, h.clone(), h, CurveSplineType::default(), GeometryAttributes::new()))
        }
        GeoValue::AttributedCurve { points, handles_left, handles_right, spline_type, attributes } => {
            Ok((points, handles_left, handles_right, spline_type, attributes))
        }
        _ => Err(format!("[CHECK] {name} '{node_id}' expected Curve input")),
    }
}

fn curve_point_tangent(points: &[Vec3], i: usize) -> Vec3 {
    if points.len() < 2 {
        return Vec3::X;
    }
    let prev = points[i.saturating_sub(1)];
    let next = points[(i + 1).min(points.len() - 1)];
    let d = next - prev;
    if d.len_sq() > 1e-24 { d.normalized() } else { Vec3::X }
}

/// Populates the NURBS context fields from stored curve attributes.
pub(super) fn nurbs_ctx(ctx: &mut FieldContext, attributes: &GeometryAttributes, i: usize, spline_type: CurveSplineType) {
    ctx.spline_type_code = spline_type.code() as i64;
    if let Some(w) = curve_attr_f64(attributes, "nurbs_weight", i) {
        ctx.nurbs_weight = w;
    }
    if let Some(o) = curve_attr_f64(attributes, "nurbs_order", 0) {
        ctx.nurbs_order = o;
    }
    if let Some(c) = curve_attr_f64(attributes, "cyclic", 0) {
        ctx.spline_cyclic = c;
    }
    if let Some(r) = curve_attr_f64(attributes, "radius", i) {
        ctx.curve_radius = r;
    }
    if let Some(t) = curve_attr_f64(attributes, "tilt", i) {
        ctx.curve_tilt = t;
    }
    if let Some(res) = curve_attr_f64(attributes, "resolution", 0) {
        ctx.spline_resolution = res;
    }
}

pub(super) fn eval_set_curve_radius(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let (curve, field): (&String, &FieldExpr) = match kind {
        GeoNodeKind::SetCurveRadius { curve, field } => (curve, field),
        GeoNodeKind::SetPointRadius { curve, radius_field } => (curve, radius_field),
        _ => unreachable!(),
    };
    let (points, handles_left, handles_right, spline_type, mut attributes) =
        match graph.eval_node(curve, external, visiting, cache)? {
            GeoValue::Curve(pts) => {
                let h = pts.clone();
                (pts, h.clone(), h, super::CurveSplineType::default(), GeometryAttributes::new())
            }
            GeoValue::AttributedCurve { points, handles_left, handles_right, spline_type, attributes } => {
                (points, handles_left, handles_right, spline_type, attributes)
            }
            _ => return Err(format!("[CHECK] SetCurveRadius '{node_id}' expected Curve input")),
        };
    let named_map = named_float_attribute_map(&attributes);
    let radii: Vec<f64> = points
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let mut ctx = field_ctx(i, points.len(), *p, Vec3::Z);
            ctx.tangent = curve_point_tangent(&points, i);
            nurbs_ctx(&mut ctx, &attributes, i, spline_type);
            ctx.named_float_attributes = Some(named_map.clone());
            field.eval(&ctx)
        })
        .collect();
    attributes.attributes.insert(
        "radius".into(),
        NamedAttribute::new("radius", AttributeDomain::Point, AttributeStorage::Float(radii)),
    );
    Ok(GeoValue::AttributedCurve { points, handles_left, handles_right, spline_type, attributes })
}

pub(super) fn eval_set_curve_tilt(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::SetCurveTilt { curve, tilt_field } = kind else { unreachable!() };
    let (points, handles_left, handles_right, spline_type, mut attributes) =
        curve_parts(graph, curve, node_id, "SetCurveTilt", external, visiting, cache)?;
    let named_map = named_float_attribute_map(&attributes);
    let mut tilts: Vec<f64> = Vec::with_capacity(points.len());
    for (i, p) in points.iter().enumerate() {
        let mut ctx = field_ctx(i, points.len(), *p, Vec3::Z);
        ctx.tangent = curve_point_tangent(&points, i);
        nurbs_ctx(&mut ctx, &attributes, i, spline_type);
        ctx.named_float_attributes = Some(named_map.clone());
        let v = tilt_field.eval(&ctx);
        if !v.is_finite() {
            return Err(format!("[CHECK] SetCurveTilt '{node_id}': tilt at point {i} must be finite (got {v})"));
        }
        tilts.push(v);
    }
    attributes.attributes.insert(
        "tilt".into(),
        NamedAttribute::new("tilt", AttributeDomain::Point, AttributeStorage::Float(tilts)),
    );
    Ok(GeoValue::AttributedCurve { points, handles_left, handles_right, spline_type, attributes })
}

pub(super) fn eval_set_nurbs_order(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::SetNurbsOrder { curve, order_field } = kind else { unreachable!() };
    let (points, handles_left, handles_right, spline_type, mut attributes) =
        curve_parts(graph, curve, node_id, "SetNurbsOrder", external, visiting, cache)?;
    if points.is_empty() {
        return Err(format!("[CHECK] SetNurbsOrder '{node_id}': curve has no points"));
    }
    let mut ctx = field_ctx(0, points.len(), points[0], Vec3::Z);
    nurbs_ctx(&mut ctx, &attributes, 0, spline_type);
    ctx.named_float_attributes = Some(named_float_attribute_map(&attributes));
    let v = order_field.eval(&ctx);
    if !v.is_finite() {
        return Err(format!("[CHECK] SetNurbsOrder '{node_id}': order must be finite (got {v})"));
    }
    let order = (v.round() as i64).clamp(1, points.len().max(1) as i64);
    attributes.attributes.insert(
        "nurbs_order".into(),
        NamedAttribute::new("nurbs_order", AttributeDomain::Curve, AttributeStorage::Int(vec![order])),
    );
    Ok(GeoValue::AttributedCurve { points, handles_left, handles_right, spline_type, attributes })
}

pub(super) fn eval_set_nurbs_weight(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::SetNurbsWeight { curve, weight_field } = kind else { unreachable!() };
    let (points, handles_left, handles_right, spline_type, mut attributes) =
        curve_parts(graph, curve, node_id, "SetNurbsWeight", external, visiting, cache)?;
    let named_map = named_float_attribute_map(&attributes);
    let mut weights: Vec<f64> = Vec::with_capacity(points.len());
    for (i, p) in points.iter().enumerate() {
        let mut ctx = field_ctx(i, points.len(), *p, Vec3::Z);
        ctx.tangent = curve_point_tangent(&points, i);
        nurbs_ctx(&mut ctx, &attributes, i, spline_type);
        ctx.named_float_attributes = Some(named_map.clone());
        let v = weight_field.eval(&ctx);
        if !v.is_finite() {
            return Err(format!("[CHECK] SetNurbsWeight '{node_id}': weight at point {i} must be finite (got {v})"));
        }
        weights.push(v.max(0.0));
    }
    attributes.attributes.insert(
        "nurbs_weight".into(),
        NamedAttribute::new("nurbs_weight", AttributeDomain::Point, AttributeStorage::Float(weights)),
    );
    Ok(GeoValue::AttributedCurve { points, handles_left, handles_right, spline_type, attributes })
}

pub(super) fn eval_set_spline_cyclic(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::SetSplineCyclic { curve, cyclic } = kind else { unreachable!() };
    let (points, handles_left, handles_right, spline_type, mut attributes) =
        curve_parts(graph, curve, node_id, "SetSplineCyclic", external, visiting, cache)?;
    let mut ctx = field_ctx(0, points.len(), points.first().copied().unwrap_or(Vec3::ZERO), Vec3::Z);
    nurbs_ctx(&mut ctx, &attributes, 0, spline_type);
    ctx.named_float_attributes = Some(named_float_attribute_map(&attributes));
    let is_cyclic = cyclic.eval(&ctx) > 0.5;
    attributes.attributes.insert(
        "cyclic".into(),
        NamedAttribute::new("cyclic", AttributeDomain::Curve, AttributeStorage::Bool(vec![is_cyclic])),
    );
    Ok(GeoValue::AttributedCurve { points, handles_left, handles_right, spline_type, attributes })
}

pub(super) fn eval_set_spline_resolution(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::SetSplineResolution { curve, resolution } = kind else { unreachable!() };
    let (points, handles_left, handles_right, spline_type, mut attributes) =
        curve_parts(graph, curve, node_id, "SetSplineResolution", external, visiting, cache)?;
    let mut ctx = field_ctx(0, points.len(), points.first().copied().unwrap_or(Vec3::ZERO), Vec3::Z);
    nurbs_ctx(&mut ctx, &attributes, 0, spline_type);
    ctx.named_float_attributes = Some(named_float_attribute_map(&attributes));
    let res_f = resolution.eval(&ctx);
    if !res_f.is_finite() {
        return Err(format!("[CHECK] SetSplineResolution '{node_id}': resolution must be finite (got {res_f})"));
    }
    let res = res_f.round().clamp(0.0, 1_000_000.0) as i64;
    attributes.attributes.insert(
        "resolution".into(),
        NamedAttribute::new("resolution", AttributeDomain::Curve, AttributeStorage::Int(vec![res])),
    );
    Ok(GeoValue::AttributedCurve { points, handles_left, handles_right, spline_type, attributes })
}

pub(super) fn eval_input_scene_time(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let _ = (graph, node_id, kind, external, visiting, cache);
    Ok(GeoValue::Float(super::field::scene_time_scope()))
}

pub(super) fn eval_offset_point_in_curve(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::OffsetPointInCurve { curve, offset } = kind else { unreachable!() };
    match graph.eval_node(curve, external, visiting, cache)? {
        GeoValue::Curve(mut pts) => {
            if pts.len() > 1 {
                let k = (*offset).rem_euclid(pts.len() as i64) as usize;
                pts.rotate_left(k);
            }
            Ok(GeoValue::Curve(pts))
        }
        other => Err(format!("[CHECK] OffsetPointInCurve '{node_id}' expected Curve, got {:?}", std::mem::discriminant(&other))),
    }
}

pub(super) fn eval_material_replace(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::MaterialReplace { mesh, from_index, to_index } = kind else { unreachable!() };
    let mut m = mesh_input(graph, mesh, node_id, "MaterialReplace", external, visiting, cache)?;
    for f in &mut m.faces {
        if f.mat_id as i64 == *from_index {
            f.mat_id = (*to_index).max(0) as u16;
        }
    }
    Ok(GeoValue::Mesh(m))
}
