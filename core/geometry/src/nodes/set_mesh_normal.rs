//! Geometry node `SetMeshNormal`, domain-aware mesh `NamedAttribute` maps
//! (Float / Vector / Color / Exists across Point, Edge, Face, FaceCorner),
//! mesh UV/surface tangent computation, `StoreNamedVectorAttribute`,
//! `StoreNamedColorAttribute`, and `EdgeVertices` multi-output bundle
//! (Fase 3 census closures).

use super::color_field::ColorFieldExpr;
use super::graph::GeometryNodeGraph;
use super::vector_field::VectorFieldExpr;
use super::*;
use crate::core::attributes::{
    mesh_edge_list, AttributeDomain, AttributeStorage, GeometryAttributes, NamedAttribute,
};
use crate::core::math::Vec3;
use crate::core::PolyMesh;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// Snapshot of all named attributes (Float / Vector / Color) resolved onto a
/// target mesh domain (with automatic domain interpolation when stored on a
/// different mesh domain).
pub(super) struct MeshAttrMaps {
    pub(super) floats: Arc<BTreeMap<String, Vec<f64>>>,
    pub(super) vecs: Arc<BTreeMap<String, Vec<Vec3>>>,
    pub(super) colors: Arc<BTreeMap<String, Vec<[f64; 4]>>>,
}

fn broadcast_or_slice<T: Clone>(vals: &[T], expected: usize, default: T) -> Vec<T> {
    if vals.len() == expected {
        vals.to_vec()
    } else if vals.len() == 1 {
        vec![vals[0].clone(); expected]
    } else if vals.is_empty() {
        vec![default; expected]
    } else {
        (0..expected)
            .map(|i| vals.get(i).cloned().unwrap_or_else(|| default.clone()))
            .collect()
    }
}

fn extract_vec3_raw(storage: &AttributeStorage, expected: usize) -> Option<Vec<Vec3>> {
    match storage {
        AttributeStorage::Float3(v) => Some(broadcast_or_slice(v, expected, Vec3::ZERO)),
        AttributeStorage::Color(v) => {
            let mapped: Vec<Vec3> = v
                .iter()
                .map(|c| Vec3::new(c[0] as f64, c[1] as f64, c[2] as f64))
                .collect();
            Some(broadcast_or_slice(&mapped, expected, Vec3::ZERO))
        }
        AttributeStorage::Float2(v) => {
            let mapped: Vec<Vec3> = v.iter().map(|p| Vec3::new(p[0], p[1], 0.0)).collect();
            Some(broadcast_or_slice(&mapped, expected, Vec3::ZERO))
        }
        AttributeStorage::Single(inner) => extract_vec3_raw(inner, expected),
        _ => None,
    }
}

fn extract_color_raw(storage: &AttributeStorage, expected: usize) -> Option<Vec<[f64; 4]>> {
    match storage {
        AttributeStorage::Color(v) => {
            let mapped: Vec<[f64; 4]> = v
                .iter()
                .map(|c| [c[0] as f64, c[1] as f64, c[2] as f64, c[3] as f64])
                .collect();
            Some(broadcast_or_slice(&mapped, expected, [0.0, 0.0, 0.0, 1.0]))
        }
        AttributeStorage::Float3(v) => {
            let mapped: Vec<[f64; 4]> = v.iter().map(|p| [p.x, p.y, p.z, 1.0]).collect();
            Some(broadcast_or_slice(&mapped, expected, [0.0, 0.0, 0.0, 1.0]))
        }
        AttributeStorage::Single(inner) => extract_color_raw(inner, expected),
        _ => None,
    }
}

fn interpolate_vec3_domain(
    mesh: &PolyMesh,
    src_domain: AttributeDomain,
    dst_domain: AttributeDomain,
    vals: &[Vec3],
) -> Vec<Vec3> {
    if src_domain == dst_domain {
        return vals.to_vec();
    }
    let to_point = |dom: AttributeDomain, v: &[Vec3]| -> Vec<Vec3> {
        match dom {
            AttributeDomain::Point => v.to_vec(),
            AttributeDomain::Face => {
                let mut sums = vec![Vec3::ZERO; mesh.verts.len()];
                let mut cnts = vec![0usize; mesh.verts.len()];
                for (fi, f) in mesh.faces.iter().enumerate() {
                    let fv = v.get(fi).copied().unwrap_or(Vec3::ZERO);
                    for &vi in &f.verts {
                        if vi < sums.len() {
                            sums[vi] += fv;
                            cnts[vi] += 1;
                        }
                    }
                }
                sums.into_iter()
                    .zip(cnts)
                    .map(|(s, c)| if c > 0 { s * (1.0 / c as f64) } else { Vec3::ZERO })
                    .collect()
            }
            AttributeDomain::Edge => {
                let edges = mesh_edge_list(mesh);
                let mut sums = vec![Vec3::ZERO; mesh.verts.len()];
                let mut cnts = vec![0usize; mesh.verts.len()];
                for (ei, &(a, b)) in edges.iter().enumerate() {
                    let ev = v.get(ei).copied().unwrap_or(Vec3::ZERO);
                    for vi in [a, b] {
                        if vi < sums.len() {
                            sums[vi] += ev;
                            cnts[vi] += 1;
                        }
                    }
                }
                sums.into_iter()
                    .zip(cnts)
                    .map(|(s, c)| if c > 0 { s * (1.0 / c as f64) } else { Vec3::ZERO })
                    .collect()
            }
            AttributeDomain::FaceCorner => {
                let mut sums = vec![Vec3::ZERO; mesh.verts.len()];
                let mut cnts = vec![0usize; mesh.verts.len()];
                let mut ci = 0usize;
                for f in &mesh.faces {
                    for &vi in &f.verts {
                        let cv = v.get(ci).copied().unwrap_or(Vec3::ZERO);
                        if vi < sums.len() {
                            sums[vi] += cv;
                            cnts[vi] += 1;
                        }
                        ci += 1;
                    }
                }
                sums.into_iter()
                    .zip(cnts)
                    .map(|(s, c)| if c > 0 { s * (1.0 / c as f64) } else { Vec3::ZERO })
                    .collect()
            }
            _ => vec![Vec3::ZERO; mesh.verts.len()],
        }
    };
    let pt_vals = to_point(src_domain, vals);
    match dst_domain {
        AttributeDomain::Point => pt_vals,
        AttributeDomain::Face => mesh
            .faces
            .iter()
            .map(|f| {
                if f.verts.is_empty() {
                    Vec3::ZERO
                } else {
                    let s = f.verts.iter().fold(Vec3::ZERO, |acc, &vi| acc + pt_vals[vi]);
                    s * (1.0 / f.verts.len() as f64)
                }
            })
            .collect(),
        AttributeDomain::Edge => mesh_edge_list(mesh)
            .iter()
            .map(|&(a, b)| (pt_vals[a] + pt_vals[b]) * 0.5)
            .collect(),
        AttributeDomain::FaceCorner => mesh
            .faces
            .iter()
            .flat_map(|f| f.verts.iter().map(|&vi| pt_vals[vi]))
            .collect(),
        _ => Vec::new(),
    }
}

fn interpolate_color_domain(
    mesh: &PolyMesh,
    src_domain: AttributeDomain,
    dst_domain: AttributeDomain,
    vals: &[[f64; 4]],
) -> Vec<[f64; 4]> {
    if src_domain == dst_domain {
        return vals.to_vec();
    }
    let rgb: Vec<Vec3> = vals.iter().map(|c| Vec3::new(c[0], c[1], c[2])).collect();
    let alpha: Vec<Vec3> = vals.iter().map(|c| Vec3::new(c[3], 0.0, 0.0)).collect();
    let rgb_dst = interpolate_vec3_domain(mesh, src_domain, dst_domain, &rgb);
    let a_dst = interpolate_vec3_domain(mesh, src_domain, dst_domain, &alpha);
    rgb_dst
        .into_iter()
        .zip(a_dst)
        .map(|(c, a)| [c.x, c.y, c.z, a.x])
        .collect()
}

/// Build float/vector/color named attribute maps for `mesh` on `target_domain`.
pub(super) fn mesh_named_attribute_maps(
    mesh: &PolyMesh,
    attributes: &GeometryAttributes,
    target_domain: AttributeDomain,
) -> MeshAttrMaps {
    let mut floats: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    let mut vecs: BTreeMap<String, Vec<Vec3>> = BTreeMap::new();
    let mut colors: BTreeMap<String, Vec<[f64; 4]>> = BTreeMap::new();

    for (name, attr) in &attributes.attributes {
        if matches!(attr.domain, AttributeDomain::Curve | AttributeDomain::Layer | AttributeDomain::Instance) {
            continue;
        }
        // Float view (handles Float/Int/Bool/Single + cross-domain interpolation).
        if let Ok(interp) = attributes.interpolate_domain(mesh, name, target_domain) {
            if let AttributeStorage::Float(v) = interp.storage {
                floats.insert(name.clone(), v);
            }
        }
        let src_len = NamedAttribute::expected_count(mesh, attr.domain, 0);
        if let Some(raw_v) = extract_vec3_raw(&attr.storage, src_len) {
            let v_dst = interpolate_vec3_domain(mesh, attr.domain, target_domain, &raw_v);
            vecs.insert(name.clone(), v_dst);
        }
        if let Some(raw_c) = extract_color_raw(&attr.storage, src_len) {
            let c_dst = interpolate_color_domain(mesh, attr.domain, target_domain, &raw_c);
            colors.insert(name.clone(), c_dst);
        }
    }

    MeshAttrMaps {
        floats: Arc::new(floats),
        vecs: Arc::new(vecs),
        colors: Arc::new(colors),
    }
}

/// Resolve per-element effective normals on `domain`, honoring any stored
/// `custom_normal` attribute produced by `SetMeshNormal`.
pub(super) fn resolved_mesh_normals(
    mesh: &PolyMesh,
    attributes: &GeometryAttributes,
    domain: AttributeDomain,
    geometric_normals: &[Vec3],
) -> Vec<Vec3> {
    let Some(attr) = attributes.get("custom_normal") else {
        return geometric_normals.to_vec();
    };
    let src_len = NamedAttribute::expected_count(mesh, attr.domain, 0);
    let Some(raw) = extract_vec3_raw(&attr.storage, src_len) else {
        return geometric_normals.to_vec();
    };
    let interp = interpolate_vec3_domain(mesh, attr.domain, domain, &raw);
    interp
        .into_iter()
        .zip(geometric_normals.iter().copied())
        .map(|(cn, gn)| {
            if cn.len_sq() > 1e-24 && cn.is_finite() {
                cn.normalized()
            } else {
                gn
            }
        })
        .collect()
}

/// Compute UV-derived or first-edge Gram-Schmidt unit tangent per face.
pub(super) fn mesh_face_tangents(mesh: &PolyMesh) -> Vec<Vec3> {
    mesh.faces
        .iter()
        .enumerate()
        .map(|(fi, f)| {
            let (_, n) = face_centroid_normal(mesh, fi);
            if f.verts.len() >= 3 {
                let p0 = mesh.verts[f.verts[0]];
                let p1 = mesh.verts[f.verts[1]];
                let p2 = mesh.verts[f.verts[2]];
                if f.uvs.len() >= 3 {
                    let du1 = (f.uvs[1][0] - f.uvs[0][0]) as f64;
                    let dv1 = (f.uvs[1][1] - f.uvs[0][1]) as f64;
                    let du2 = (f.uvs[2][0] - f.uvs[0][0]) as f64;
                    let dv2 = (f.uvs[2][1] - f.uvs[0][1]) as f64;
                    let det = du1 * dv2 - du2 * dv1;
                    if det.abs() > 1e-12 {
                        let e1 = p1 - p0;
                        let e2 = p2 - p0;
                        let raw_t = (e1 * dv2 - e2 * dv1) * (1.0 / det);
                        let ortho = raw_t - n * raw_t.dot(n);
                        if ortho.len_sq() > 1e-24 {
                            return ortho.normalized();
                        }
                    }
                }
                let e = p1 - p0;
                let ortho = e - n * e.dot(n);
                if ortho.len_sq() > 1e-24 {
                    return ortho.normalized();
                }
            }
            let fallback = if n.x.abs() < 0.9 { Vec3::X } else { Vec3::Y };
            let t = fallback - n * fallback.dot(n);
            if t.len_sq() > 1e-24 { t.normalized() } else { Vec3::X }
        })
        .collect()
}

/// Compute per-vertex unit tangents by averaging incident face tangents and
/// orthonormalizing against vertex normals.
pub(super) fn mesh_vertex_tangents(mesh: &PolyMesh, vnormals: &[Vec3]) -> Vec<Vec3> {
    let ft = mesh_face_tangents(mesh);
    let mut accum = vec![Vec3::ZERO; mesh.verts.len()];
    for (fi, f) in mesh.faces.iter().enumerate() {
        for &vi in &f.verts {
            if vi < accum.len() {
                accum[vi] += ft[fi];
            }
        }
    }
    accum
        .into_iter()
        .enumerate()
        .map(|(i, t)| {
            let n = vnormals.get(i).copied().unwrap_or(Vec3::Z);
            let ortho = t - n * t.dot(n);
            if ortho.len_sq() > 1e-24 {
                ortho.normalized()
            } else {
                let fallback = if n.x.abs() < 0.9 { Vec3::X } else { Vec3::Y };
                let f = fallback - n * fallback.dot(n);
                if f.len_sq() > 1e-24 { f.normalized() } else { Vec3::X }
            }
        })
        .collect()
}

fn parse_mesh_domain(domain: &str, op: &str, node_id: &str) -> Result<AttributeDomain, String> {
    match domain.trim().to_ascii_lowercase().as_str() {
        "point" | "vertex" => Ok(AttributeDomain::Point),
        "face" => Ok(AttributeDomain::Face),
        "edge" => Ok(AttributeDomain::Edge),
        "" | "corner" | "facecorner" | "face_corner" | "free" => Ok(AttributeDomain::FaceCorner),
        other => Err(format!("[CHECK] {op} '{node_id}' unsupported domain '{other}'")),
    }
}

/// Evaluate `GeoNodeKind::SetMeshNormal` (Blender `node_geo_set_mesh_normal.cc`).
pub(super) fn eval_set_mesh_normal(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::SetMeshNormal {
        input,
        normal_field,
        selection_field,
        domain,
    } = kind
    else {
        unreachable!()
    };
    let (mesh, mut attributes) = match graph.eval_node(input, external, visiting, cache)? {
        GeoValue::Attributed { mesh, attributes } => (mesh, attributes),
        other => (GeometryNodeGraph::coerce_to_mesh(other)?, GeometryAttributes::new()),
    };
    let dom = parse_mesh_domain(domain, "SetMeshNormal", node_id)?;
    if dom == AttributeDomain::Edge {
        return Err(format!(
            "[CHECK] SetMeshNormal '{node_id}' does not support edge domain (use point, face, or corner)"
        ));
    }
    let topology = Arc::new(MeshTopology::from_mesh(&mesh));
    let maps = mesh_named_attribute_maps(&mesh, &attributes, dom);
    let values: Vec<Vec3> = match dom {
        AttributeDomain::Point => {
            let geom_n = vertex_normals(&mesh);
            let normals = resolved_mesh_normals(&mesh, &attributes, dom, &geom_n);
            let tangents = mesh_vertex_tangents(&mesh, &normals);
            let islands = compute_island_ids(&mesh);
            let neighbors = compute_neighbor_info(&mesh);
            mesh.verts
                .iter()
                .enumerate()
                .map(|(i, pos)| {
                    let ctx = FieldContext {
                        index: i,
                        count: mesh.verts.len(),
                        pos: *pos,
                        normal: normals[i],
                        tangent: tangents[i],
                        id: i as i64,
                        island_id: islands[i] as i64,
                        neighbor_count: neighbors.vert_counts[i] as f64,
                        is_boundary: neighbors.vert_boundary[i],
                        topology: Some(topology.clone()),
                        named_float_attributes: Some(maps.floats.clone()),
                        named_vec_attributes: Some(maps.vecs.clone()),
                        named_color_attributes: Some(maps.colors.clone()),
                        scene_time_s: super::field::scene_time_scope(),
                        ..Default::default()
                    };
                    let sel = selection_field.as_ref().map(|f| f.eval(&ctx) > 0.5).unwrap_or(true);
                    if sel {
                        let v = normal_field.eval_vec(&ctx);
                        if v.len_sq() > 1e-24 && v.is_finite() { v.normalized() } else { normals[i] }
                    } else {
                        normals[i]
                    }
                })
                .collect()
        }
        AttributeDomain::Face => {
            let geom_n: Vec<Vec3> = (0..mesh.faces.len())
                .map(|fi| face_centroid_normal(&mesh, fi).1)
                .collect();
            let normals = resolved_mesh_normals(&mesh, &attributes, dom, &geom_n);
            let tangents = mesh_face_tangents(&mesh);
            (0..mesh.faces.len())
                .map(|fi| {
                    let (centroid, gn) = face_centroid_normal(&mesh, fi);
                    let ctx = FieldContext {
                        index: fi,
                        count: mesh.faces.len(),
                        pos: centroid,
                        normal: normals[fi],
                        tangent: tangents[fi],
                        face_area: geometry_set_ops::face_area_of(&mesh, fi),
                        is_planar: geometry_set_ops::face_is_planar(&mesh, fi, centroid, gn),
                        material_index: mesh.faces[fi].mat_id as i64,
                        id: fi as i64,
                        topology: Some(topology.clone()),
                        named_float_attributes: Some(maps.floats.clone()),
                        named_vec_attributes: Some(maps.vecs.clone()),
                        named_color_attributes: Some(maps.colors.clone()),
                        scene_time_s: super::field::scene_time_scope(),
                        ..Default::default()
                    };
                    let sel = selection_field.as_ref().map(|f| f.eval(&ctx) > 0.5).unwrap_or(true);
                    if sel {
                        let v = normal_field.eval_vec(&ctx);
                        if v.len_sq() > 1e-24 && v.is_finite() { v.normalized() } else { normals[fi] }
                    } else {
                        normals[fi]
                    }
                })
                .collect()
        }
        AttributeDomain::FaceCorner => {
            let vnorms = vertex_normals(&mesh);
            let total: usize = mesh.faces.iter().map(|f| f.verts.len()).sum();
            let geom_cn: Vec<Vec3> = mesh
                .faces
                .iter()
                .flat_map(|f| f.verts.iter().map(|&vi| vnorms[vi]))
                .collect();
            let normals = resolved_mesh_normals(&mesh, &attributes, dom, &geom_cn);
            let ftangents = mesh_face_tangents(&mesh);
            let mut out = Vec::with_capacity(total);
            let mut corner = 0usize;
            for (fi, face) in mesh.faces.iter().enumerate() {
                let (centroid, fnrm) = face_centroid_normal(&mesh, fi);
                let area = geometry_set_ops::face_area_of(&mesh, fi);
                let planar = geometry_set_ops::face_is_planar(&mesh, fi, centroid, fnrm);
                for (ci, &vi) in face.verts.iter().enumerate() {
                    let uv_c = face.uvs.get(ci).copied().unwrap_or([0.0, 0.0]);
                    let ctx = FieldContext {
                        index: corner,
                        count: total,
                        pos: mesh.verts[vi],
                        normal: normals[corner],
                        tangent: ftangents[fi],
                        face_area: area,
                        is_planar: planar,
                        material_index: face.mat_id as i64,
                        id: corner as i64,
                        uv: [uv_c[0] as f64, uv_c[1] as f64],
                        corner_index: corner as i64,
                        topology: Some(topology.clone()),
                        named_float_attributes: Some(maps.floats.clone()),
                        named_vec_attributes: Some(maps.vecs.clone()),
                        named_color_attributes: Some(maps.colors.clone()),
                        scene_time_s: super::field::scene_time_scope(),
                        ..Default::default()
                    };
                    let sel = selection_field.as_ref().map(|f| f.eval(&ctx) > 0.5).unwrap_or(true);
                    let n_out = if sel {
                        let v = normal_field.eval_vec(&ctx);
                        if v.len_sq() > 1e-24 && v.is_finite() { v.normalized() } else { normals[corner] }
                    } else {
                        normals[corner]
                    };
                    out.push(n_out);
                    corner += 1;
                }
            }
            out
        }
        _ => unreachable!(),
    };
    attributes.set(
        &mesh,
        0,
        NamedAttribute::new("custom_normal", dom, AttributeStorage::Float3(values)),
    )?;
    Ok(GeoValue::Attributed { mesh, attributes })
}

/// Evaluate `GeoNodeKind::StoreNamedVectorAttribute` across all mesh domains.
pub(super) fn eval_store_named_vector_attribute(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::StoreNamedVectorAttribute {
        input,
        name,
        domain,
        value_field,
    } = kind
    else {
        unreachable!()
    };
    let (mesh, mut attributes) = match graph.eval_node(input, external, visiting, cache)? {
        GeoValue::Attributed { mesh, attributes } => (mesh, attributes),
        other => (GeometryNodeGraph::coerce_to_mesh(other)?, GeometryAttributes::new()),
    };
    let dom = parse_mesh_domain(domain, "StoreNamedVectorAttribute", node_id)?;
    let vals = eval_mesh_domain(&mesh, &attributes, dom, |ctx| value_field.eval_vec(ctx));
    attributes.set(
        &mesh,
        0,
        NamedAttribute::new(name.clone(), dom, AttributeStorage::Float3(vals)),
    )?;
    Ok(GeoValue::Attributed { mesh, attributes })
}

/// Evaluate `GeoNodeKind::StoreNamedColorAttribute` across all mesh domains.
pub(super) fn eval_store_named_color_attribute(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::StoreNamedColorAttribute {
        input,
        name,
        domain,
        value_field,
    } = kind
    else {
        unreachable!()
    };
    let (mesh, mut attributes) = match graph.eval_node(input, external, visiting, cache)? {
        GeoValue::Attributed { mesh, attributes } => (mesh, attributes),
        other => (GeometryNodeGraph::coerce_to_mesh(other)?, GeometryAttributes::new()),
    };
    let dom = parse_mesh_domain(domain, "StoreNamedColorAttribute", node_id)?;
    let vals: Vec<[f32; 4]> = eval_mesh_domain(&mesh, &attributes, dom, |ctx| {
        let c = value_field.eval_color(ctx);
        [c[0] as f32, c[1] as f32, c[2] as f32, c[3] as f32]
    });
    attributes.set(
        &mesh,
        0,
        NamedAttribute::new(name.clone(), dom, AttributeStorage::Color(vals)),
    )?;
    Ok(GeoValue::Attributed { mesh, attributes })
}

fn eval_mesh_domain<T, F>(
    mesh: &PolyMesh,
    attributes: &GeometryAttributes,
    dom: AttributeDomain,
    mut f: F,
) -> Vec<T>
where
    F: FnMut(&FieldContext) -> T,
{
    let topology = Arc::new(MeshTopology::from_mesh(mesh));
    let maps = mesh_named_attribute_maps(mesh, attributes, dom);
    match dom {
        AttributeDomain::Point => {
            let geom_n = vertex_normals(mesh);
            let normals = resolved_mesh_normals(mesh, attributes, dom, &geom_n);
            let tangents = mesh_vertex_tangents(mesh, &normals);
            let islands = compute_island_ids(mesh);
            let neighbors = compute_neighbor_info(mesh);
            mesh.verts
                .iter()
                .enumerate()
                .map(|(i, pos)| {
                    f(&FieldContext {
                        index: i,
                        count: mesh.verts.len(),
                        pos: *pos,
                        normal: normals[i],
                        tangent: tangents[i],
                        id: i as i64,
                        island_id: islands[i] as i64,
                        neighbor_count: neighbors.vert_counts[i] as f64,
                        is_boundary: neighbors.vert_boundary[i],
                        topology: Some(topology.clone()),
                        named_float_attributes: Some(maps.floats.clone()),
                        named_vec_attributes: Some(maps.vecs.clone()),
                        named_color_attributes: Some(maps.colors.clone()),
                        scene_time_s: super::field::scene_time_scope(),
                        ..Default::default()
                    })
                })
                .collect()
        }
        AttributeDomain::Face => {
            let geom_n: Vec<Vec3> = (0..mesh.faces.len())
                .map(|fi| face_centroid_normal(mesh, fi).1)
                .collect();
            let normals = resolved_mesh_normals(mesh, attributes, dom, &geom_n);
            let tangents = mesh_face_tangents(mesh);
            (0..mesh.faces.len())
                .map(|fi| {
                    let (centroid, gn) = face_centroid_normal(mesh, fi);
                    f(&FieldContext {
                        index: fi,
                        count: mesh.faces.len(),
                        pos: centroid,
                        normal: normals[fi],
                        tangent: tangents[fi],
                        face_area: geometry_set_ops::face_area_of(mesh, fi),
                        is_planar: geometry_set_ops::face_is_planar(mesh, fi, centroid, gn),
                        material_index: mesh.faces[fi].mat_id as i64,
                        id: fi as i64,
                        topology: Some(topology.clone()),
                        named_float_attributes: Some(maps.floats.clone()),
                        named_vec_attributes: Some(maps.vecs.clone()),
                        named_color_attributes: Some(maps.colors.clone()),
                        scene_time_s: super::field::scene_time_scope(),
                        ..Default::default()
                    })
                })
                .collect()
        }
        AttributeDomain::Edge => {
            let vnorms = vertex_normals(mesh);
            let edges = mesh_edge_list(mesh);
            let edge_count = edges.len();
            edges
                .iter()
                .enumerate()
                .map(|(ei, &(a, b))| {
                    let dir = mesh.verts[b] - mesh.verts[a];
                    let tangent = if dir.len_sq() > 1e-24 { dir.normalized() } else { Vec3::X };
                    f(&FieldContext {
                        index: ei,
                        count: edge_count,
                        pos: (mesh.verts[a] + mesh.verts[b]) * 0.5,
                        normal: (vnorms[a] + vnorms[b]).normalized(),
                        tangent,
                        id: ei as i64,
                        topology: Some(topology.clone()),
                        named_float_attributes: Some(maps.floats.clone()),
                        named_vec_attributes: Some(maps.vecs.clone()),
                        named_color_attributes: Some(maps.colors.clone()),
                        scene_time_s: super::field::scene_time_scope(),
                        ..Default::default()
                    })
                })
                .collect()
        }
        AttributeDomain::FaceCorner => {
            let vnorms = vertex_normals(mesh);
            let total: usize = mesh.faces.iter().map(|f| f.verts.len()).sum();
            let geom_cn: Vec<Vec3> = mesh
                .faces
                .iter()
                .flat_map(|f| f.verts.iter().map(|&vi| vnorms[vi]))
                .collect();
            let normals = resolved_mesh_normals(mesh, attributes, dom, &geom_cn);
            let ftangents = mesh_face_tangents(mesh);
            let mut out = Vec::with_capacity(total);
            let mut corner = 0usize;
            for (fi, face) in mesh.faces.iter().enumerate() {
                let (centroid, fnrm) = face_centroid_normal(mesh, fi);
                let area = geometry_set_ops::face_area_of(mesh, fi);
                let planar = geometry_set_ops::face_is_planar(mesh, fi, centroid, fnrm);
                for (ci, &vi) in face.verts.iter().enumerate() {
                    let uv_c = face.uvs.get(ci).copied().unwrap_or([0.0, 0.0]);
                    out.push(f(&FieldContext {
                        index: corner,
                        count: total,
                        pos: mesh.verts[vi],
                        normal: normals[corner],
                        tangent: ftangents[fi],
                        face_area: area,
                        is_planar: planar,
                        material_index: face.mat_id as i64,
                        id: corner as i64,
                        uv: [uv_c[0] as f64, uv_c[1] as f64],
                        corner_index: corner as i64,
                        topology: Some(topology.clone()),
                        named_float_attributes: Some(maps.floats.clone()),
                        named_vec_attributes: Some(maps.vecs.clone()),
                        named_color_attributes: Some(maps.colors.clone()),
                        scene_time_s: super::field::scene_time_scope(),
                        ..Default::default()
                    }));
                    corner += 1;
                }
            }
            out
        }
        _ => Vec::new(),
    }
}

/// Evaluate `GeoNodeKind::EdgeVertices` (Blender Input Mesh Edge Vertices
/// full multi-output bundle: `vertex_index_1`, `vertex_index_2`, `edge_length`,
/// `edge_count`).
pub(super) fn eval_edge_vertices(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::EdgeVertices { mesh } = kind else {
        unreachable!()
    };
    let m = GeometryNodeGraph::coerce_to_mesh(graph.eval_node(mesh, external, visiting, cache)?)
        .map_err(|e| format!("[CHECK] EdgeVertices '{node_id}': {e}"))?;
    let edges = mesh_edge_list(&m);
    let idx1: Vec<GeoValue> = edges.iter().map(|&(a, _)| GeoValue::Float(a as f64)).collect();
    let idx2: Vec<GeoValue> = edges.iter().map(|&(_, b)| GeoValue::Float(b as f64)).collect();
    let lens: Vec<GeoValue> = edges
        .iter()
        .map(|&(a, b)| GeoValue::Float((m.verts[b] - m.verts[a]).len()))
        .collect();
    let mut bundle = BTreeMap::new();
    bundle.insert("vertex_index_1".to_string(), GeoValue::List(idx1));
    bundle.insert("vertex_index_2".to_string(), GeoValue::List(idx2));
    bundle.insert("edge_length".to_string(), GeoValue::List(lens));
    bundle.insert("edge_count".to_string(), GeoValue::Float(edges.len() as f64));
    Ok(GeoValue::Bundle(bundle))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nodes::field::FieldExpr;

    #[test]
    fn set_mesh_normal_and_named_attributes_across_mesh_domains() {
        let mut nodes = BTreeMap::new();
        nodes.insert(
            "cube".to_string(),
            GeoNodeKind::Cube { sx: 2.0, sy: 2.0, sz: 2.0 },
        );
        // 1. Store float attribute on Point domain, read it back in Face & Point domains.
        nodes.insert(
            "store_f".to_string(),
            GeoNodeKind::StoreNamedAttribute {
                input: "cube".to_string(),
                name: "weight".to_string(),
                domain: "point".to_string(),
                value_field: Box::new(FieldExpr::Const { value: 0.25 }),
            },
        );
        // 2. Store vector attribute on Point domain using Tangent field.
        nodes.insert(
            "store_v".to_string(),
            GeoNodeKind::StoreNamedVectorAttribute {
                input: "store_f".to_string(),
                name: "dir".to_string(),
                domain: "point".to_string(),
                value_field: Box::new(VectorFieldExpr::Tangent),
            },
        );
        // 3. Store color attribute on Face domain, then read it back via NamedColorAttribute.
        nodes.insert(
            "store_c".to_string(),
            GeoNodeKind::StoreNamedColorAttribute {
                input: "store_v".to_string(),
                name: "tint".to_string(),
                domain: "face".to_string(),
                value_field: Box::new(ColorFieldExpr::ConstColor { value: [0.2, 0.4, 0.8, 1.0] }),
            },
        );
        // 4. SetMeshNormal on point domain using NamedVectorAttribute("dir") fallback +Z.
        nodes.insert(
            "set_n".to_string(),
            GeoNodeKind::SetMeshNormal {
                input: "store_c".to_string(),
                normal_field: Box::new(VectorFieldExpr::ConstVec { value: [0.0, 0.0, 1.0] }),
                selection_field: Some(Box::new(FieldExpr::NamedAttributeExists {
                    name: "dir".to_string(),
                })),
                domain: "point".to_string(),
            },
        );
        // 5. SetPosition uses custom_normal (+Z) * NamedFloatAttribute("weight" = 0.25):
        //    every vertex shifts by +0.25 along Z!
        nodes.insert(
            "moved".to_string(),
            GeoNodeKind::SetPosition {
                input: "set_n".to_string(),
                offset_field: Box::new(FieldExpr::NamedFloatAttribute {
                    name: "weight".to_string(),
                    fallback: Box::new(FieldExpr::Const { value: 99.0 }),
                }),
                selection_field: Some(Box::new(FieldExpr::NamedAttributeExists {
                    name: "tint".to_string(),
                })),
            },
        );
        // 6. Verify NamedColorAttribute round-trip on Point domain (cross-domain interpolated from Face).
        nodes.insert(
            "copy_c".to_string(),
            GeoNodeKind::StoreNamedColorAttribute {
                input: "moved".to_string(),
                name: "tint_pt".to_string(),
                domain: "point".to_string(),
                value_field: Box::new(ColorFieldExpr::NamedColorAttribute {
                    name: "tint".to_string(),
                    fallback: Box::new(ColorFieldExpr::ConstColor { value: [0.0; 4] }),
                }),
            },
        );
        // 7. Verify NamedAttributeExists returns 0.0 for missing attribute.
        nodes.insert(
            "exists_miss".to_string(),
            GeoNodeKind::StoreNamedAttribute {
                input: "copy_c".to_string(),
                name: "miss_flag".to_string(),
                domain: "point".to_string(),
                value_field: Box::new(FieldExpr::NamedAttributeExists {
                    name: "does_not_exist".to_string(),
                }),
            },
        );

        let graph = GeometryNodeGraph {
            nodes,
            output_node: "exists_miss".to_string(),
        };
        let GeoValue::Attributed { mesh, attributes } =
            graph.evaluate_viewer("exists_miss", &BTreeMap::new()).unwrap()
        else {
            panic!("expected Attributed output");
        };
        // Cube originally had z in [-1, 1]; shifted +0.25 along custom_normal (+Z) => [-0.75, 1.25].
        let min_z = mesh.verts.iter().map(|v| v.z).fold(f64::INFINITY, f64::min);
        let max_z = mesh.verts.iter().map(|v| v.z).fold(f64::NEG_INFINITY, f64::max);
        assert!((min_z - (-0.75)).abs() < 1e-9 && (max_z - 1.25).abs() < 1e-9, "z range: {min_z}..{max_z}");
        // Tangents stored in "dir" must all be unit vectors.
        let dir = attributes.get("dir").expect("dir attr");
        if let AttributeStorage::Float3(vs) = &dir.storage {
            assert_eq!(vs.len(), 8);
            for v in vs {
                assert!((v.len() - 1.0).abs() < 1e-9, "tangent must be unit: {v:?}");
            }
        } else {
            panic!("dir must be Float3");
        }
        // Cross-domain interpolated color attribute "tint_pt" matches [0.2, 0.4, 0.8, 1.0].
        let tint_pt = attributes.get("tint_pt").expect("tint_pt attr");
        if let AttributeStorage::Color(cs) = &tint_pt.storage {
            assert_eq!(cs.len(), 8);
            for c in cs {
                assert!((c[0] - 0.2).abs() < 1e-5 && (c[2] - 0.8).abs() < 1e-5, "color: {c:?}");
            }
        } else {
            panic!("tint_pt must be Color");
        }
        // Missing attribute check yielded 0.0 everywhere.
        let miss = attributes.get("miss_flag").expect("miss_flag");
        if let AttributeStorage::Float(fs) = &miss.storage {
            assert!(fs.iter().all(|&x| x == 0.0));
        } else {
            panic!("miss_flag must be Float");
        }
    }

    #[test]
    fn edge_vertices_bundle_and_edge_length_field() {
        let mut nodes = BTreeMap::new();
        nodes.insert(
            "cube".to_string(),
            GeoNodeKind::Cube { sx: 2.0, sy: 2.0, sz: 2.0 },
        );
        nodes.insert(
            "ev".to_string(),
            GeoNodeKind::EdgeVertices { mesh: "cube".to_string() },
        );
        nodes.insert(
            "elen".to_string(),
            GeoNodeKind::StoreNamedAttribute {
                input: "cube".to_string(),
                name: "len".to_string(),
                domain: "edge".to_string(),
                value_field: Box::new(FieldExpr::EdgeLength),
            },
        );
        let g1 = GeometryNodeGraph { nodes: nodes.clone(), output_node: "ev".to_string() };
        let GeoValue::Bundle(b) = g1.evaluate_viewer("ev", &BTreeMap::new()).unwrap() else {
            panic!("expected Bundle");
        };
        assert!(matches!(b.get("edge_count"), Some(GeoValue::Float(n)) if (*n - 12.0).abs() < 1e-9));
        let GeoValue::List(lens) = b.get("edge_length").unwrap() else {
            panic!("expected List");
        };
        assert_eq!(lens.len(), 12);
        assert!(lens.iter().all(|v| matches!(v, GeoValue::Float(x) if (*x - 2.0).abs() < 1e-9)));

        let g2 = GeometryNodeGraph { nodes, output_node: "elen".to_string() };
        let GeoValue::Attributed { attributes, .. } = g2.evaluate_viewer("elen", &BTreeMap::new()).unwrap() else {
            panic!("expected Attributed");
        };
        let AttributeStorage::Float(es) = &attributes.get("len").unwrap().storage else {
            panic!("expected Float");
        };
        assert_eq!(es.len(), 12);
        assert!(es.iter().all(|&x| (x - 2.0).abs() < 1e-9));
    }

    #[test]
    fn curve_tangent_field_matches_spline_direction() {
        let mut nodes = BTreeMap::new();
        nodes.insert(
            "line".to_string(),
            GeoNodeKind::LineCurve {
                points: vec![[0.0, 0.0, 0.0], [3.0, 4.0, 0.0], [6.0, 8.0, 0.0]],
            },
        );
        // Unit tangent along (3, 4, 0) is (0.6, 0.8, 0.0).
        nodes.insert(
            "rad".to_string(),
            GeoNodeKind::SetCurveRadius {
                curve: "line".to_string(),
                field: Box::new(FieldExpr::TangentY),
            },
        );
        let g = GeometryNodeGraph { nodes, output_node: "rad".to_string() };
        let GeoValue::AttributedCurve { attributes, .. } = g.evaluate_viewer("rad", &BTreeMap::new()).unwrap() else {
            panic!("expected AttributedCurve");
        };
        let AttributeStorage::Float(rs) = &attributes.get("radius").unwrap().storage else {
            panic!("expected Float radius");
        };
        assert_eq!(rs.len(), 3);
        assert!(rs.iter().all(|&r| (r - 0.8).abs() < 1e-9), "tangents: {rs:?}");
    }
}
