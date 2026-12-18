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

/// Deforms curve control points rigidly from the closest surface triangle's
/// local orthonormal frame on `rest_surface` onto `deformed_surface`.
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
            // Concatenate points + handles so every handle shares the root frame rigidly.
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
    delaunay_2d_constrained(points_in, &[]).map(|(m, _, _)| m)
}

/// Constrained 2D Delaunay triangulation (Bowyer-Watson + cavity ear-clipping
/// CDT edge insertion) over XY projections. Returns `(mesh, orig_vert_indices, tri_orig_indices)`.
pub fn delaunay_2d_constrained(
    points_in: &[Vec3],
    edges_in: &[(usize, usize)],
) -> Result<(PolyMesh, Vec<usize>, Vec<[usize; 3]>), String> {
    let mut pts: Vec<Vec3> = Vec::new();
    let mut orig_vert_idx: Vec<usize> = Vec::new();
    let mut in_to_dedup: Vec<usize> = vec![0; points_in.len()];
    let mut seen: HashMap<(u64, u64), usize> = HashMap::new();
    for (orig_i, p) in points_in.iter().enumerate() {
        let key = (p.x.to_bits(), p.y.to_bits());
        if let Some(&di) = seen.get(&key) {
            in_to_dedup[orig_i] = di;
        } else {
            let di = pts.len();
            seen.insert(key, di);
            pts.push(*p);
            orig_vert_idx.push(orig_i);
            in_to_dedup[orig_i] = di;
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
        let (a, mut b, mut c) = (a0, b0, c0);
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

    // Filter out super-triangle faces before enforcing constrained interior edges.
    let mut fin_tris: Vec<[usize; 3]> = Vec::new();
    for t in tris {
        if t.iter().any(|&i| i >= n) {
            continue;
        }
        let o = orient(t[0], t[1], t[2], &all);
        if o > 0.0 {
            fin_tris.push([t[0], t[1], t[2]]);
        } else if o < 0.0 {
            fin_tris.push([t[0], t[2], t[1]]);
        }
    }
    if fin_tris.is_empty() {
        return Err("[CHECK] Delaunay2D: points are collinear".into());
    }

    // Enforce constrained segments via cavity extraction + CCW ear clipping.
    let seg_cross = |a: usize, b: usize, c: usize, d: usize| -> bool {
        if a == c || a == d || b == c || b == d {
            return false;
        }
        let o1 = orient(a, b, c, &all);
        let o2 = orient(a, b, d, &all);
        let o3 = orient(c, d, a, &all);
        let o4 = orient(c, d, b, &all);
        o1 * o2 < 0.0 && o3 * o4 < 0.0
    };
    let ear_clip_ccw = |mut poly: Vec<usize>, out: &mut Vec<[usize; 3]>| {
        let mut guard = poly.len() * poly.len() + 8;
        while poly.len() >= 3 && guard > 0 {
            guard -= 1;
            if poly.len() == 3 {
                let o = orient(poly[0], poly[1], poly[2], &all);
                if o > 0.0 {
                    out.push([poly[0], poly[1], poly[2]]);
                } else if o < 0.0 {
                    out.push([poly[0], poly[2], poly[1]]);
                }
                break;
            }
            let m = poly.len();
            let mut clipped = false;
            for i in 0..m {
                let prev = poly[(i + m - 1) % m];
                let cur = poly[i];
                let next = poly[(i + 1) % m];
                if orient(prev, cur, next, &all) <= 0.0 {
                    continue;
                }
                let pt_in_tri = |p: usize| -> bool {
                    orient(prev, cur, p, &all) >= 0.0
                        && orient(cur, next, p, &all) >= 0.0
                        && orient(next, prev, p, &all) >= 0.0
                };
                let empty = (0..m)
                    .filter(|&k| k != i && k != (i + m - 1) % m && k != (i + 1) % m)
                    .all(|k| !pt_in_tri(poly[k]));
                if empty {
                    out.push([prev, cur, next]);
                    poly.remove(i);
                    clipped = true;
                    break;
                }
            }
            if !clipped {
                // Degenerate collinear remainder fallback fan.
                for i in 1..poly.len() - 1 {
                    let o = orient(poly[0], poly[i], poly[i + 1], &all);
                    if o > 0.0 {
                        out.push([poly[0], poly[i], poly[i + 1]]);
                    }
                }
                break;
            }
        }
    };

    let mut constraint_queue: Vec<(usize, usize)> = edges_in
        .iter()
        .filter_map(|&(a, b)| {
            let da = *in_to_dedup.get(a)?;
            let db = *in_to_dedup.get(b)?;
            if da != db { Some((da, db)) } else { None }
        })
        .collect();
    while let Some((u, v)) = constraint_queue.pop() {
        let already = fin_tris.iter().any(|t| {
            [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])]
                .iter()
                .any(|&(a, b)| (a == u && b == v) || (a == v && b == u))
        });
        if already {
            continue;
        }
        // Check if segment (u, v) passes through an intermediate point w cleanly.
        let split_w = (0..n).find(|&w| {
            w != u
                && w != v
                && orient(u, v, w, &all).abs() <= 1e-10
                && {
                    let (ux, uy) = all[u];
                    let (vx, vy) = all[v];
                    let (wx, wy) = all[w];
                    let t = (wx - ux) * (vx - ux) + (wy - uy) * (vy - uy);
                    let len2 = (vx - ux) * (vx - ux) + (vy - uy) * (vy - uy);
                    t > 1e-12 && t < len2 - 1e-12
                }
        });
        if let Some(w) = split_w {
            constraint_queue.push((w, v));
            constraint_queue.push((u, w));
            continue;
        }
        let mut cross_tris = Vec::new();
        for (ti, t) in fin_tris.iter().enumerate() {
            let edges = [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])];
            if edges.iter().any(|&(a, b)| seg_cross(u, v, a, b)) {
                cross_tris.push(ti);
            }
        }
        if cross_tris.is_empty() {
            continue;
        }
        let mut dir_counts: BTreeMap<(usize, usize), usize> = BTreeMap::new();
        let mut keep = vec![true; fin_tris.len()];
        for &ti in &cross_tris {
            keep[ti] = false;
            let t = fin_tris[ti];
            for &(a, b) in &[(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                if dir_counts.remove(&(b, a)).is_none() {
                    *dir_counts.entry((a, b)).or_default() += 1;
                }
            }
        }
        fin_tris = fin_tris
            .into_iter()
            .zip(keep)
            .filter(|(_, k)| *k)
            .map(|(t, _)| t)
            .collect();
        let mut next_edge: BTreeMap<usize, usize> = BTreeMap::new();
        for ((a, b), cnt) in dir_counts {
            if cnt > 0 {
                next_edge.insert(a, b);
            }
        }
        if next_edge.contains_key(&u) && next_edge.contains_key(&v) {
            let mut chain_low = vec![u];
            let mut cur = u;
            while cur != v {
                if let Some(&nx) = next_edge.get(&cur) {
                    chain_low.push(nx);
                    cur = nx;
                    if chain_low.len() > n + 2 {
                        break;
                    }
                } else {
                    break;
                }
            }
            let mut chain_high = vec![v];
            let mut cur = v;
            while cur != u {
                if let Some(&nx) = next_edge.get(&cur) {
                    chain_high.push(nx);
                    cur = nx;
                    if chain_high.len() > n + 2 {
                        break;
                    }
                } else {
                    break;
                }
            }
            if chain_low.last() == Some(&v) && chain_high.last() == Some(&u) {
                ear_clip_ccw(chain_low, &mut fin_tris);
                ear_clip_ccw(chain_high, &mut fin_tris);
            }
        }
    }

    let mut out = PolyMesh::new();
    for p in &pts {
        out.add_vert(*p);
    }
    let mut tri_orig: Vec<[usize; 3]> = Vec::with_capacity(fin_tris.len());
    for t in &fin_tris {
        out.add_face(smallvec::smallvec![t[0], t[1], t[2]], 1, None);
        tri_orig.push([orig_vert_idx[t[0]], orig_vert_idx[t[1]], orig_vert_idx[t[2]]]);
    }
    Ok((out, orig_vert_idx, tri_orig))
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
    let mut edges: BTreeSet<(usize, usize)> = BTreeSet::new();
    for face in &m.faces {
        let len = face.verts.len();
        for i in 0..len {
            let a = face.verts[i];
            let b = face.verts[(i + 1) % len];
            if a != b {
                edges.insert(if a < b { (a, b) } else { (b, a) });
            }
        }
    }
    let edge_vec: Vec<(usize, usize)> = edges.into_iter().collect();
    let (out, _, _) = delaunay_2d_constrained(&m.verts, &edge_vec)?;
    Ok(GeoValue::Mesh(out))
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

/// True-distance point clustering for Merge Points (audit F40):
/// union-find over pairs within `d` (spatial-hash neighbor search);
/// merged position is the cluster average. Returns representative
/// positions (first-appearance order), old->new remap, and the first
/// source index of each cluster.
fn merge_point_clusters(pts: &[Vec3], d: f64) -> (Vec<Vec3>, Vec<usize>, Vec<usize>) {
    let n = pts.len();
    let mut parent: Vec<usize> = (0..n).collect();
    fn find(parent: &mut [usize], mut x: usize) -> usize {
        while parent[x] != x {
            parent[x] = parent[parent[x]];
            x = parent[x];
        }
        x
    }
    fn union(parent: &mut [usize], a: usize, b: usize) {
        let (ra, rb) = (find(parent, a), find(parent, b));
        if ra != rb {
            let (lo, hi) = if ra < rb { (ra, rb) } else { (rb, ra) };
            parent[hi] = lo;
        }
    }
    if d == 0.0 {
        let mut by_key: std::collections::HashMap<(i64, i64, i64), usize> =
            std::collections::HashMap::new();
        for (i, p) in pts.iter().enumerate() {
            let key = (p.x.to_bits() as i64, p.y.to_bits() as i64, p.z.to_bits() as i64);
            if let Some(&first) = by_key.get(&key) {
                union(&mut parent, first, i);
            } else {
                by_key.insert(key, i);
            }
        }
    } else {
        let cell_of = |p: Vec3| {
            (
                (p.x / d).floor() as i64,
                (p.y / d).floor() as i64,
                (p.z / d).floor() as i64,
            )
        };
        let mut cells: std::collections::HashMap<(i64, i64, i64), Vec<usize>> =
            std::collections::HashMap::new();
        for (i, p) in pts.iter().enumerate() {
            cells.entry(cell_of(*p)).or_default().push(i);
        }
        let d2 = d * d;
        for (i, p) in pts.iter().enumerate() {
            let (cx, cy, cz) = cell_of(*p);
            for dx in -1..=1 {
                for dy in -1..=1 {
                    for dz in -1..=1 {
                        if let Some(bucket) = cells.get(&(cx + dx, cy + dy, cz + dz)) {
                            for &j in bucket {
                                if j > i && (pts[j] - *p).len_sq() <= d2 {
                                    union(&mut parent, i, j);
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    let mut root_to_new: std::collections::HashMap<usize, usize> = std::collections::HashMap::new();
    let mut positions: Vec<Vec3> = Vec::new();
    let mut counts: Vec<f64> = Vec::new();
    let mut reps: Vec<usize> = Vec::new();
    let mut remap = vec![0usize; n];
    for i in 0..n {
        let r = find(&mut parent, i);
        let ni = *root_to_new.entry(r).or_insert_with(|| {
            positions.push(Vec3::ZERO);
            counts.push(0.0);
            reps.push(i);
            positions.len() - 1
        });
        remap[i] = ni;
        positions[ni] += pts[i];
        counts[ni] += 1.0;
    }
    for (p, c) in positions.iter_mut().zip(counts.iter()) {
        *p = *p / *c;
    }
    (positions, remap, reps)
}

fn merge_points_into_mesh(m: &PolyMesh, d: f64) -> PolyMesh {
    let (positions, remap, _reps) = merge_point_clusters(&m.verts, d);
    let mut out = m.clone();
    out.verts = positions;
    out.faces.retain_mut(|f| {
        for v in f.verts.iter_mut() {
            *v = remap[*v];
        }
        let mut uniq: Vec<usize> = Vec::new();
        for &v in &f.verts {
            if uniq.last() != Some(&v) {
                uniq.push(v);
            }
        }
        if uniq.len() >= 2 && uniq.first() == uniq.last() {
            uniq.pop();
        }
        f.verts = uniq.into_iter().collect();
        f.verts.len() >= 3
    });
    // Vertex-aligned layers are stale after merging: drop them rather
    // than leave misaligned data (per-face layers ride along).
    out.vertex_normals.clear();
    out.skin_vertices.clear();
    if !out.edge_creases.is_empty() {
        let mut creases = std::collections::BTreeMap::new();
        for (&(a, b), &w) in out.edge_creases.iter() {
            if a >= remap.len() || b >= remap.len() {
                continue;
            }
            let (ra, rb) = (remap[a], remap[b]);
            if ra == rb {
                continue;
            }
            let k = crate::mesh::edge_key(ra, rb);
            let e = creases.entry(k).or_insert(w);
            if w > *e {
                *e = w;
            }
        }
        out.edge_creases = creases;
    }
    out
}

pub(super) fn eval_merge_points(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::MergePoints { input, distance } = kind else {
        unreachable!()
    };
    let d = *distance;
    if !d.is_finite() || d < 0.0 {
        return Err(format!(
            "[CHECK] MergePoints '{node_id}': distance must be finite and >= 0 (got {d})"
        ));
    }
    match graph.eval_node(input, external, visiting, cache)? {
        GeoValue::Mesh(m) => Ok(GeoValue::Mesh(merge_points_into_mesh(&m, d))),
        GeoValue::Attributed { mesh, .. } => {
            Ok(GeoValue::Mesh(merge_points_into_mesh(&mesh, d)))
        }
        GeoValue::Points(samples) => {
            let pts: Vec<Vec3> = samples.iter().map(|s| s.pos).collect();
            let (positions, _remap, reps) = merge_point_clusters(&pts, d);
            let merged: Vec<PointSample> = positions
                .iter()
                .zip(reps.iter())
                .map(|(&pos, &ri)| {
                    let mut s = samples[ri].clone();
                    s.pos = pos;
                    s
                })
                .collect();
            Ok(GeoValue::Points(merged))
        }
        GeoValue::Curve(pts) => {
            let (positions, _remap, _reps) = merge_point_clusters(&pts, d);
            Ok(GeoValue::Curve(positions))
        }
        GeoValue::AttributedCurve {
            points,
            handles_left,
            handles_right,
            spline_type,
            attributes,
        } => {
            let (positions, _remap, reps) = merge_point_clusters(&points, d);
            let pick = |handles: &[Vec3], rep: usize| {
                handles.get(rep).copied().unwrap_or(points[rep])
            };
            Ok(GeoValue::AttributedCurve {
                handles_left: reps.iter().map(|&r| pick(&handles_left, r)).collect(),
                handles_right: reps.iter().map(|&r| pick(&handles_right, r)).collect(),
                points: positions,
                spline_type,
                attributes,
            })
        }
        other => Err(format!(
            "[CHECK] MergePoints '{node_id}': unsupported input {:?}",
            std::mem::discriminant(&other)
        )),
    }
}

pub(super) fn eval_set_point_cloud_type(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::SetPointCloudType { input, selection } = kind else {
        unreachable!()
    };
    // Audit F40 residual: convert mesh/curve geometry to a point
    // cloud (Blender Set Point Cloud Type). The selection field
    // filters kept points; unselected-component splitting of mixed
    // curve geometry is not represented.
    let keep = |ctx: &FieldContext| selection.as_ref().map_or(true, |f| f.eval(ctx) > 0.5);
    let samples: Vec<PointSample> = match graph.eval_node(input, external, visiting, cache)? {
        GeoValue::Mesh(m) | GeoValue::Attributed { mesh: m, .. } => {
            let normals = vertex_normals(&m);
            let count = m.verts.len();
            m.verts
                .iter()
                .enumerate()
                .filter_map(|(i, &pos)| {
                    let ctx = FieldContext {
                        index: i,
                        count,
                        pos,
                        normal: normals[i],
                        ..Default::default()
                    };
                    keep(&ctx).then_some(PointSample {
                        pos,
                        normal: normals[i],
                        yaw_rad: 0.0,
                    })
                })
                .collect()
        }
        GeoValue::Points(samples) => {
            let count = samples.len();
            samples
                .into_iter()
                .enumerate()
                .filter_map(|(i, s)| {
                    let ctx = FieldContext {
                        index: i,
                        count,
                        pos: s.pos,
                        normal: s.normal,
                        ..Default::default()
                    };
                    keep(&ctx).then_some(s)
                })
                .collect()
        }
        GeoValue::Curve(pts) | GeoValue::AttributedCurve { points: pts, .. } => {
            let count = pts.len();
            pts.iter()
                .enumerate()
                .filter_map(|(i, &pos)| {
                    let dir = if count == 1 {
                        Vec3::Z
                    } else if i == 0 {
                        pts[1] - pts[0]
                    } else if i + 1 == count {
                        pts[i] - pts[i - 1]
                    } else {
                        pts[i + 1] - pts[i - 1]
                    };
                    let normal = if dir.len_sq() > 1e-24 {
                        dir.normalized()
                    } else {
                        Vec3::Z
                    };
                    let ctx = FieldContext {
                        index: i,
                        count,
                        pos,
                        normal,
                        ..Default::default()
                    };
                    keep(&ctx).then_some(PointSample {
                        pos,
                        normal,
                        yaw_rad: 0.0,
                    })
                })
                .collect()
        }
        other => {
            return Err(format!(
                "[CHECK] SetPointCloudType '{node_id}': unsupported input {:?}",
                std::mem::discriminant(&other)
            ));
        }
    };
    Ok(GeoValue::Points(samples))
}

pub(super) fn eval_face_group_boundaries(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::FaceGroupBoundaries { mesh } = kind else {
        unreachable!()
    };
    // Audit F40 residual: boundary edges between faces of different
    // face sets (persistent ids, D5), emitted as curve point pairs.
    // Connected boundary paths are not represented (GeoValue curves
    // are single splines); mesh outer boundary edges are excluded.
    let m = mesh_input(
        graph,
        mesh,
        node_id,
        "FaceGroupBoundaries",
        external,
        visiting,
        cache,
    )?;
    let assignment = crate::core::shaping::deform::face_set_ids(&m);
    let mut edge_faces: std::collections::BTreeMap<(usize, usize), Vec<usize>> =
        std::collections::BTreeMap::new();
    for (fi, f) in m.faces.iter().enumerate() {
        for i in 0..f.verts.len() {
            let a = f.verts[i];
            let b = f.verts[(i + 1) % f.verts.len()];
            if a != b {
                edge_faces
                    .entry(crate::mesh::edge_key(a, b))
                    .or_default()
                    .push(fi);
            }
        }
    }
    let mut pts: Vec<Vec3> = Vec::new();
    for (&(a, b), fs) in &edge_faces {
        if fs.len() == 2 && assignment[fs[0]] != assignment[fs[1]] {
            pts.push(m.verts[a]);
            pts.push(m.verts[b]);
        }
    }
    Ok(GeoValue::Curve(pts))
}

pub(super) fn eval_set_geometry_name(
    graph: &GeometryNodeGraph,
    _node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::SetGeometryName { geometry, name } = kind else {
        unreachable!()
    };
    // Audit F40 residual: assign name attribute to geometry.
    let val = graph.eval_node(geometry, external, visiting, cache)?;
    Ok(match val {
        GeoValue::Mesh(mut m) => {
            m.name = Some(name.clone());
            GeoValue::Mesh(m)
        }
        GeoValue::Curve(pts) => {
            // Curve has no name field (Vec<Vec3>), pass through.
            GeoValue::Curve(pts)
        }
        GeoValue::Points(pts) => {
            // PointCloud.name exists (checked mesh.rs PointCloud struct).
            // Actually PointCloud is not in mesh.rs, GeoValue::Points is Vec<Sample>.
            // No name field on Sample; pass through.
            GeoValue::Points(pts)
        }
        other => other,
    })
}

pub(super) fn eval_geometry_materials(
    graph: &GeometryNodeGraph,
    _node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::GeometryMaterials { geometry } = kind else {
        unreachable!()
    };
    // Audit F40 residual: return material list from geometry as List of names.
    let val = graph.eval_node(geometry, external, visiting, cache)?;
    let materials = match val {
        GeoValue::Mesh(ref m) => &m.materials,
        GeoValue::Attributed { ref mesh, .. } => &mesh.materials,
        _ => return Ok(GeoValue::List(Vec::new())),
    };
    Ok(GeoValue::List(
        materials
            .iter()
            .map(|mat| GeoValue::Str(mat.name.clone()))
            .collect(),
    ))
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
    let mut heap: BinaryHeap<(std::cmp::Reverse<OrderedF64>, usize)> = BinaryHeap::new();
    for &s in sources {
        if s < n {
            dist[s] = 0.0;
            heap.push((std::cmp::Reverse(OrderedF64(0.0)), s));
        }
    }
    while let Some((std::cmp::Reverse(OrderedF64(d)), u)) = heap.pop() {
        if d > dist[u] {
            continue;
        }
        for &(v, w) in &adj[u] {
            let nd = d + w;
            if nd < dist[v] {
                dist[v] = nd;
                heap.push((std::cmp::Reverse(OrderedF64(nd)), v));
            }
        }
    }
    Ok(attributed(m, "path_length", AttributeDomain::Point, AttributeStorage::Float(dist)))
}

#[derive(Clone, Copy, PartialEq)]
struct OrderedF64(f64);
impl Eq for OrderedF64 {}
impl PartialOrd for OrderedF64 {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for OrderedF64 {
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
