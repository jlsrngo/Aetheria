//! Geometry node evaluation: eval_attribute nodes (`geometry::nodes::eval_attribute`, parity G38 split).
//! Extracted arm bodies from `GeometryNodeGraph::eval_node`; dispatch stays in `graph.rs`.

use super::graph::{reduce_field_over_mesh, FieldReduction, GeometryNodeGraph};
use super::*;
use crate::core::attributes::{AttributeDomain, AttributeStorage, GeometryAttributes, NamedAttribute};
use crate::core::math::Vec3;
use crate::core::PolyMesh;
use std::collections::{BTreeMap, BTreeSet};

#[inline]
fn extract_mesh_attrs(val: GeoValue) -> Result<(PolyMesh, GeometryAttributes), String> {
    match val {
        GeoValue::Attributed { mut mesh, mut attributes } => {
            let mut merged = mesh.named_attributes.clone();
            merged.merge_from(&attributes);
            mesh.named_attributes = merged.clone();
            attributes = merged;
            Ok((mesh, attributes))
        }
        other => {
            let mesh = GeometryNodeGraph::coerce_to_mesh(other)?;
            let attrs = mesh.named_attributes.clone();
            Ok((mesh, attrs))
        }
    }
}

#[inline]
fn attributed_mesh_out(mut mesh: PolyMesh, attributes: GeometryAttributes) -> GeoValue {
    mesh.named_attributes = attributes.clone();
    GeoValue::Attributed { mesh, attributes }
}


pub(super) fn eval_set_position(
    graph: &GeometryNodeGraph,
    _node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::SetPosition { input,
                offset_field,
                selection_field, } = kind else { unreachable!() };
    match graph.eval_node(input, external, visiting, cache)? {
        GeoValue::Curve(mut pts) => {
            let count = pts.len();
            for i in 0..count {
                let ctx = FieldContext { index: i, count, pos: pts[i], normal: Vec3::Z, ..Default::default() };
                if selection_field.as_ref().map(|f| f.eval(&ctx) > 0.5).unwrap_or(true) {
                    pts[i] = pts[i] + Vec3::Z * offset_field.eval(&ctx);
                }
            }
            return Ok(GeoValue::Curve(pts));
        }
        GeoValue::AttributedCurve { mut points, handles_left, handles_right, spline_type, attributes } => {
            let count = points.len();
            for i in 0..count {
                let ctx = FieldContext { index: i, count, pos: points[i], normal: Vec3::Z, ..Default::default() };
                if selection_field.as_ref().map(|f| f.eval(&ctx) > 0.5).unwrap_or(true) {
                    points[i] = points[i] + Vec3::Z * offset_field.eval(&ctx);
                }
            }
            return Ok(GeoValue::AttributedCurve { points, handles_left, handles_right, spline_type, attributes });
        }
        GeoValue::GreasePencil(mut gp) => {
            let total: usize = gp.strokes.iter().map(|s| s.points.len()).sum();
            let mut global = 0usize;
            for stroke in &mut gp.strokes {
                for p in &mut stroke.points {
                    let ctx = FieldContext { index: global, count: total, pos: *p, normal: Vec3::Z, ..Default::default() };
                    global += 1;
                    if selection_field.as_ref().map(|f| f.eval(&ctx) > 0.5).unwrap_or(true) {
                        *p = *p + Vec3::Z * offset_field.eval(&ctx);
                    }
                }
            }
            return Ok(GeoValue::GreasePencil(gp));
        }
        other => {
            let (mut mesh, attributes) = extract_mesh_attrs(other)?;
            let geom_normals = vertex_normals(&mesh);
            let normals = super::set_mesh_normal::resolved_mesh_normals(
                &mesh,
                &attributes,
                AttributeDomain::Point,
                &geom_normals,
            );
            let tangents = super::set_mesh_normal::mesh_vertex_tangents(&mesh, &normals);
            let maps = super::set_mesh_normal::mesh_named_attribute_maps(
                &mesh,
                &attributes,
                AttributeDomain::Point,
            );
            let islands = compute_island_ids(&mesh);
            let neighbors = compute_neighbor_info(&mesh);
            let topology = std::sync::Arc::new(MeshTopology::from_mesh(&mesh));
            let count = mesh.verts.len();
            for i in 0..count {
                let ctx = FieldContext {
                    index: i,
                    count,
                    pos: mesh.verts[i],
                    normal: normals[i],
                    tangent: tangents[i],
                    seed: 0,
                    id: i as i64,
                    island_id: islands[i] as i64,
                    neighbor_count: neighbors.vert_counts[i] as f64,
                    is_boundary: neighbors.vert_boundary[i],
                    topology: Some(topology.clone()),
                    named_float_attributes: Some(maps.floats.clone()),
                    named_vec_attributes: Some(maps.vecs.clone()),
                    named_color_attributes: Some(maps.colors.clone()),
                    ..Default::default()
                };
                let selected = selection_field
                    .as_ref()
                    .map(|f| f.eval(&ctx) > 0.5)
                    .unwrap_or(true);
                if selected {
                    mesh.verts[i] = mesh.verts[i] + normals[i] * offset_field.eval(&ctx);
                }
            }
            Ok(attributed_mesh_out(mesh, attributes))
        }
    }
}

pub(super) fn eval_delete_geometry(
    graph: &GeometryNodeGraph,
    _node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::DeleteGeometry { input,
                selection_field,
                invert, } = kind else { unreachable!() };
    Ok(    {
                let mesh = GeometryNodeGraph::coerce_to_mesh(graph.eval_node(input, external, visiting, cache)?)?;
                let mut kept_faces: Vec<crate::core::mesh::Face> = Vec::new();
                let mut remap: BTreeMap<usize, usize> = BTreeMap::new();
                let mut verts: Vec<Vec3> = Vec::new();
                let mut new_to_old: Vec<usize> = Vec::new();
                let mut face_sources: Vec<(usize, Vec<usize>)> = Vec::new();
                let topology = std::sync::Arc::new(MeshTopology::from_mesh(&mesh));
                for (fi, face) in mesh.faces.iter().enumerate() {
                    let (centroid, normal) = face_centroid_normal(&mesh, fi);
                    let ctx = FieldContext {
                        index: fi,
                        count: mesh.faces.len(),
                        pos: centroid,
                        normal,
                        seed: 0,
                        face_area: geometry_set_ops::face_area_of(&mesh, fi),
                        is_planar: geometry_set_ops::face_is_planar(&mesh, fi, centroid, normal),
                        material_index: face.mat_id as i64,
                        id: fi as i64,
                        topology: Some(topology.clone()),
                    ..Default::default() };
                    let selected = selection_field.eval(&ctx) > 0.5;
                    if selected == *invert {
                        let mut new_face = face.clone();
                        new_face.verts = face
                            .verts
                            .iter()
                            .map(|&vi| {
                                let next = verts.len();
                                *remap.entry(vi).or_insert_with(|| {
                                    verts.push(mesh.verts[vi]);
                                    new_to_old.push(vi);
                                    next
                                })
                            })
                            .collect();
                        face_sources.push((fi, (0..face.verts.len()).collect()));
                        kept_faces.push(new_face);
                    }
                }
                let mut out = PolyMesh::new();
                out.verts = verts;
                out.faces = kept_faces;
                out.materials = mesh.materials.clone();
                out.surfaces = mesh.surfaces.clone();
                out.smooth_angle_deg = mesh.smooth_angle_deg;
                out.weighted_normals = mesh.weighted_normals;
                out.pivot = mesh.pivot;
                out.name = mesh.name.clone();
                for &(a, b) in &mesh.loose_edges {
                    if let (Some(&na), Some(&nb)) = (remap.get(&a), remap.get(&b)) {
                        if na != nb {
                            out.loose_edges.insert(crate::core::model::mesh::edge_key(na, nb));
                        }
                    }
                }
                let mut old_to_new = vec![usize::MAX; mesh.verts.len()];
                for (&old_v, &new_v) in &remap {
                    if old_v < old_to_new.len() {
                        old_to_new[old_v] = new_v;
                    }
                }
                PolyMesh::remap_vertex_attrs(&mesh, &mut out, &new_to_old);
                PolyMesh::remap_edge_attrs(&mesh, &mut out, &old_to_new);
                PolyMesh::remap_face_corner_attrs_from_sources(&mesh, &mut out, &face_sources);
                GeoValue::Mesh(out)
            })
}

pub(super) fn eval_store_named_attribute(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::StoreNamedAttribute { input,
                name,
                domain,
                value_field, } = kind else { unreachable!() };
    Ok(    {
                let (mesh, mut attributes) = match graph.eval_node(input, external, visiting, cache)? {
                    GeoValue::Attributed { mut mesh, mut attributes } => {
                        let mut merged = mesh.named_attributes.clone();
                        merged.merge_from(&attributes);
                        mesh.named_attributes = merged.clone();
                        attributes = merged;
                        (mesh, attributes)
                    }
                    other => {
                        let m = GeometryNodeGraph::coerce_to_mesh(other)?;
                        let a = m.named_attributes.clone();
                        (m, a)
                    }
                };
                let dom = match domain.trim().to_ascii_lowercase().as_str() {
                    "point" => AttributeDomain::Point,
                    "face" => AttributeDomain::Face,
                    "edge" => AttributeDomain::Edge,
                    "corner" | "facecorner" | "face_corner" => AttributeDomain::FaceCorner,
                    other => {
                        return Err(format!(
                            "[CHECK] StoreNamedAttribute '{node_id}' unsupported domain '{other}'"
                        ))
                    }
                };
                let topology = std::sync::Arc::new(MeshTopology::from_mesh(&mesh));
                let maps = super::set_mesh_normal::mesh_named_attribute_maps(&mesh, &attributes, dom);
                let values: Vec<f64> = match dom {
                    AttributeDomain::Point => {
                        let geom_n = vertex_normals(&mesh);
                        let normals = super::set_mesh_normal::resolved_mesh_normals(
                            &mesh,
                            &attributes,
                            AttributeDomain::Point,
                            &geom_n,
                        );
                        let tangents = super::set_mesh_normal::mesh_vertex_tangents(&mesh, &normals);
                        let islands = compute_island_ids(&mesh);
                        let neighbors = compute_neighbor_info(&mesh);
                        mesh.verts
                            .iter()
                            .enumerate()
                            .map(|(i, pos)| {
                                value_field.eval(&FieldContext {
                                    index: i,
                                    count: mesh.verts.len(),
                                    pos: *pos,
                                    normal: normals[i],
                                    tangent: tangents[i],
                                    seed: 0,
                                    id: i as i64,
                                    island_id: islands[i] as i64,
                                    neighbor_count: neighbors.vert_counts[i] as f64,
                                    is_boundary: neighbors.vert_boundary[i],
                                    topology: Some(topology.clone()),
                                    named_float_attributes: Some(maps.floats.clone()),
                                    named_vec_attributes: Some(maps.vecs.clone()),
                                    named_color_attributes: Some(maps.colors.clone()),
                                ..Default::default() })
                            })
                            .collect()
                    }
                    AttributeDomain::Face => {
                        let ftangents = super::set_mesh_normal::mesh_face_tangents(&mesh);
                        (0..mesh.faces.len())
                            .map(|fi| {
                                let (centroid, normal) = face_centroid_normal(&mesh, fi);
                                value_field.eval(&FieldContext {
                                    index: fi,
                                    count: mesh.faces.len(),
                                    pos: centroid,
                                    normal,
                                    tangent: ftangents[fi],
                                    seed: 0,
                                    face_area: geometry_set_ops::face_area_of(&mesh, fi),
                                    is_planar: geometry_set_ops::face_is_planar(&mesh, fi, centroid, normal),
                                    material_index: mesh.faces[fi].mat_id as i64,
                                    id: fi as i64,
                                    topology: Some(topology.clone()),
                                    named_float_attributes: Some(maps.floats.clone()),
                                    named_vec_attributes: Some(maps.vecs.clone()),
                                    named_color_attributes: Some(maps.colors.clone()),
                                ..Default::default() })
                            })
                            .collect()
                    }
                    AttributeDomain::Edge => {
                        let normals = vertex_normals(&mesh);
                        let edges = crate::core::attributes::mesh_edge_list(&mesh);
                        let ecount = edges.len();
                        edges
                            .iter()
                            .enumerate()
                            .map(|(ei, &(a, b))| {
                                let dir = mesh.verts[b] - mesh.verts[a];
                                let tangent = if dir.len_sq() > 1e-24 { dir.normalized() } else { Vec3::X };
                                value_field.eval(&FieldContext {
                                    index: ei,
                                    count: ecount,
                                    pos: (mesh.verts[a] + mesh.verts[b]) * 0.5,
                                    normal: (normals[a] + normals[b]) * 0.5,
                                    tangent,
                                    seed: 0,
                                    id: ei as i64,
                                    topology: Some(topology.clone()),
                                    named_float_attributes: Some(maps.floats.clone()),
                                    named_vec_attributes: Some(maps.vecs.clone()),
                                    named_color_attributes: Some(maps.colors.clone()),
                                ..Default::default() })
                            })
                            .collect()
                    }
                    AttributeDomain::FaceCorner => {
                        let normals = vertex_normals(&mesh);
                        let ftangents = super::set_mesh_normal::mesh_face_tangents(&mesh);
                        let total: usize = mesh.faces.iter().map(|f| f.verts.len()).sum();
                        let mut corner_values = Vec::with_capacity(total);
                        let mut corner = 0usize;
                        for (fi, face) in mesh.faces.iter().enumerate() {
                            let (centroid, normal) = face_centroid_normal(&mesh, fi);
                            let area = geometry_set_ops::face_area_of(&mesh, fi);
                            let planar =
                                geometry_set_ops::face_is_planar(&mesh, fi, centroid, normal);
                            for (ci, &vi) in face.verts.iter().enumerate() {
                                let uv_c = face.uvs.get(ci).copied().unwrap_or([0.0, 0.0]);
                                corner_values.push(value_field.eval(&FieldContext {
                                    index: corner,
                                    count: total,
                                    pos: mesh.verts[vi],
                                    normal: normals[vi],
                                    tangent: ftangents[fi],
                                    seed: 0,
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
                                ..Default::default() }));
                                corner += 1;
                            }
                        }
                        corner_values
                    }
                    _ => unreachable!(),
                };
                attributes.set(
                    &mesh,
                    0,
                    NamedAttribute::new(name.clone(), dom, AttributeStorage::Float(values)),
                )?;
                attributed_mesh_out(mesh, attributes)
            })
}

pub(super) fn eval_set_id(
    graph: &GeometryNodeGraph,
    _node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::SetId { input, id_field } = kind else { unreachable!() };
    Ok(    {
                let (mesh, mut attributes) = match graph.eval_node(input, external, visiting, cache)? {
                    GeoValue::Attributed { mut mesh, mut attributes } => {
                        let mut merged = mesh.named_attributes.clone();
                        merged.merge_from(&attributes);
                        mesh.named_attributes = merged.clone();
                        attributes = merged;
                        (mesh, attributes)
                    }
                    other => {
                        let m = GeometryNodeGraph::coerce_to_mesh(other)?;
                        let a = m.named_attributes.clone();
                        (m, a)
                    }
                };
                let normals = vertex_normals(&mesh);
                let islands = compute_island_ids(&mesh);
                let neighbors = compute_neighbor_info(&mesh);
                let topology = std::sync::Arc::new(MeshTopology::from_mesh(&mesh));
                let values: Vec<f64> = mesh
                    .verts
                    .iter()
                    .enumerate()
                    .map(|(i, pos)| {
                        id_field.eval(&FieldContext {
                            index: i,
                            count: mesh.verts.len(),
                            pos: *pos,
                            normal: normals[i],
                            seed: 0,
                            id: i as i64,
                            island_id: islands[i] as i64,
                        neighbor_count: neighbors.vert_counts[i] as f64,
                        is_boundary: neighbors.vert_boundary[i],
                            topology: Some(topology.clone()),
                        ..Default::default() })
                    })
                    .collect();
                attributes.set(
                    &mesh,
                    0,
                    NamedAttribute::new("id", AttributeDomain::Point, AttributeStorage::Float(values)),
                )?;
                attributed_mesh_out(mesh, attributes)
            })
}

pub(super) fn eval_delete_points(
    graph: &GeometryNodeGraph,
    _node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::DeletePoints { input,
                selection_field,
                invert, } = kind else { unreachable!() };
    Ok(    {
                let mesh = GeometryNodeGraph::coerce_to_mesh(graph.eval_node(input, external, visiting, cache)?)?;
                let normals = vertex_normals(&mesh);
                let islands = compute_island_ids(&mesh);
                let neighbors = compute_neighbor_info(&mesh);
                let topology = std::sync::Arc::new(MeshTopology::from_mesh(&mesh));
                let mut remap: BTreeMap<usize, usize> = BTreeMap::new();
                let mut verts: Vec<Vec3> = Vec::new();
                for (i, pos) in mesh.verts.iter().enumerate() {
                    let ctx = FieldContext {
                        index: i,
                        count: mesh.verts.len(),
                        pos: *pos,
                        normal: normals[i],
                        seed: 0,
                        id: i as i64,
                        island_id: islands[i] as i64,
                        neighbor_count: neighbors.vert_counts[i] as f64,
                        is_boundary: neighbors.vert_boundary[i],
                        topology: Some(topology.clone()),
                    ..Default::default() };
                    let selected = selection_field.eval(&ctx) > 0.5;
                    if selected == *invert {
                        remap.insert(i, verts.len());
                        verts.push(*pos);
                    }
                }
                let mut out = PolyMesh::new();
                out.materials = mesh.materials.clone();
                out.verts = verts;
                for face in &mesh.faces {
                    if face.verts.iter().all(|vi| remap.contains_key(vi)) {
                        let mut nf = face.clone();
                        nf.verts = face.verts.iter().map(|vi| remap[vi]).collect();
                        out.faces.push(nf);
                    }
                }
                GeoValue::Mesh(out)
            })
}

pub(super) fn eval_rename_attribute(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::RenameAttribute { input,
                old_name,
                new_name, } = kind else { unreachable!() };
    Ok(    {
                let (mesh, mut attributes) = match graph.eval_node(input, external, visiting, cache)? {
                    GeoValue::Attributed { mut mesh, mut attributes } => {
                        let mut merged = mesh.named_attributes.clone();
                        merged.merge_from(&attributes);
                        mesh.named_attributes = merged.clone();
                        attributes = merged;
                        (mesh, attributes)
                    }
                    other => {
                        let m = GeometryNodeGraph::coerce_to_mesh(other)?;
                        let a = m.named_attributes.clone();
                        (m, a)
                    }
                };
                let Some(mut attr) = attributes.remove(old_name) else {
                    return Err(format!("[CHECK] RenameAttribute '{node_id}': attribute '{old_name}' not found"));
                };
                attr.name = new_name.clone();
                attributes.set(&mesh, 0, attr)?;
                attributed_mesh_out(mesh, attributes)
            })
}

pub(super) fn eval_remove_attribute(
    graph: &GeometryNodeGraph,
    _node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::RemoveAttribute { input, name } = kind else { unreachable!() };
    Ok(    {
                let (mesh, mut attributes) = match graph.eval_node(input, external, visiting, cache)? {
                    GeoValue::Attributed { mut mesh, mut attributes } => {
                        let mut merged = mesh.named_attributes.clone();
                        merged.merge_from(&attributes);
                        mesh.named_attributes = merged.clone();
                        attributes = merged;
                        (mesh, attributes)
                    }
                    other => {
                        let m = GeometryNodeGraph::coerce_to_mesh(other)?;
                        let a = m.named_attributes.clone();
                        (m, a)
                    }
                };
                attributes.remove(name);
                attributed_mesh_out(mesh, attributes)
            })
}

pub(super) fn eval_blur_attribute(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::BlurAttribute { input,
                name,
                iterations, } = kind else { unreachable!() };
    Ok(    {
                let (mesh, mut attributes) = match graph.eval_node(input, external, visiting, cache)? {
                    GeoValue::Attributed { mut mesh, mut attributes } => {
                        let mut merged = mesh.named_attributes.clone();
                        merged.merge_from(&attributes);
                        mesh.named_attributes = merged.clone();
                        attributes = merged;
                        (mesh, attributes)
                    }
                    other => {
                        let m = GeometryNodeGraph::coerce_to_mesh(other)?;
                        let a = m.named_attributes.clone();
                        (m, a)
                    }
                };
                let Some(attr) = attributes.get(name).cloned() else {
                    return Err(format!("[CHECK] BlurAttribute '{node_id}': attribute '{name}' not found"));
                };
                if attr.domain != AttributeDomain::Point {
                    return Err(format!("[CHECK] BlurAttribute '{node_id}' only supports Point domain (got {:?})", attr.domain));
                }
                let AttributeStorage::Float(mut values) = attr.storage.clone() else {
                    return Err("[CHECK] BlurAttribute requires Float storage".into());
                };
                // Neighbor adjacency from faces.
                let mut neighbors: Vec<std::collections::BTreeSet<usize>> =
                    vec![std::collections::BTreeSet::new(); mesh.verts.len()];
                for face in &mesh.faces {
                    let m = face.verts.len();
                    for i in 0..m {
                        let a = face.verts[i];
                        let b = face.verts[(i + 1) % m];
                        if a != b {
                            neighbors[a].insert(b);
                            neighbors[b].insert(a);
                        }
                    }
                }
                for _ in 0..(*iterations).clamp(1, 64) {
                    let prev = values.clone();
                    for (i, ns) in neighbors.iter().enumerate() {
                        if ns.is_empty() {
                            continue;
                        }
                        let avg: f64 = ns.iter().map(|&ni| prev[ni]).sum::<f64>() / ns.len() as f64;
                        values[i] = (prev[i] + avg) * 0.5;
                    }
                }
                attributes.set(
                    &mesh,
                    0,
                    NamedAttribute::new(name.clone(), AttributeDomain::Point, AttributeStorage::Float(values)),
                )?;
                attributed_mesh_out(mesh, attributes)
            })
}

pub(super) fn eval_evaluate_on_domain(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::EvaluateOnDomain { input,
                attribute,
                domain, } = kind else { unreachable!() };
    Ok(    {
                let (mesh, mut attributes) = match graph.eval_node(input, external, visiting, cache)? {
                    GeoValue::Attributed { mut mesh, mut attributes } => {
                        let mut merged = mesh.named_attributes.clone();
                        merged.merge_from(&attributes);
                        mesh.named_attributes = merged.clone();
                        attributes = merged;
                        (mesh, attributes)
                    }
                    other => {
                        let m = GeometryNodeGraph::coerce_to_mesh(other)?;
                        let a = m.named_attributes.clone();
                        (m, a)
                    }
                };
                let target = match domain.trim().to_ascii_lowercase().as_str() {
                    "point" => AttributeDomain::Point,
                    "face" => AttributeDomain::Face,
                    "edge" => AttributeDomain::Edge,
                    "corner" | "facecorner" | "face_corner" => AttributeDomain::FaceCorner,
                    other => {
                        return Err(format!(
                            "[CHECK] EvaluateOnDomain '{node_id}' unsupported domain '{other}'"
                        ))
                    }
                };
                let converted = attributes.interpolate_domain(&mesh, attribute, target)?;
                attributes.set(&mesh, 0, converted)?;
                attributed_mesh_out(mesh, attributes)
            })
}

pub(super) fn eval_transfer_attribute_node(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::TransferAttributeNode { input,
                source,
                attribute, } = kind else { unreachable!() };
    Ok(    {
                let (mesh, mut attributes) = match graph.eval_node(input, external, visiting, cache)? {
                    GeoValue::Attributed { mut mesh, mut attributes } => {
                        let mut merged = mesh.named_attributes.clone();
                        merged.merge_from(&attributes);
                        mesh.named_attributes = merged.clone();
                        attributes = merged;
                        (mesh, attributes)
                    }
                    other => {
                        let m = GeometryNodeGraph::coerce_to_mesh(other)?;
                        let a = m.named_attributes.clone();
                        (m, a)
                    }
                };
                let (src_mesh, src_attrs) = match graph.eval_node(source, external, visiting, cache)? {
                    GeoValue::Attributed { mesh, attributes } => (mesh, attributes),
                    other => (GeometryNodeGraph::coerce_to_mesh(other)?, GeometryAttributes::new()),
                };
                let copied = src_attrs
                    .get(attribute)
                    .cloned()
                    .ok_or_else(|| format!("[CHECK] TransferAttribute '{node_id}': source has no '{attribute}'"))?;
                copied.validate_on_mesh(&mesh, 0).map_err(|e| {
                    format!("[CHECK] TransferAttribute '{node_id}': {e} (source mesh assumed same topology; source verts={})", src_mesh.verts.len())
                })?;
                attributes.set(&mesh, 0, copied)?;
                attributed_mesh_out(mesh, attributes)
            })
}

pub(super) fn eval_sample_index_attribute(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::SampleIndexAttribute { input,
                source_attribute,
                dest_attribute,
                index_field, } = kind else { unreachable!() };
    Ok(    {
                let (mesh, mut attributes) = match graph.eval_node(input, external, visiting, cache)? {
                    GeoValue::Attributed { mut mesh, mut attributes } => {
                        let mut merged = mesh.named_attributes.clone();
                        merged.merge_from(&attributes);
                        mesh.named_attributes = merged.clone();
                        attributes = merged;
                        (mesh, attributes)
                    }
                    other => {
                        let m = GeometryNodeGraph::coerce_to_mesh(other)?;
                        let a = m.named_attributes.clone();
                        (m, a)
                    }
                };
                let source_values: Vec<f64> = {
                    let attr = attributes
                        .get(source_attribute)
                        .ok_or_else(|| format!("[CHECK] SampleIndex '{node_id}': no attribute '{source_attribute}'"))?;
                    match &attr.storage {
                        AttributeStorage::Float(v) => v.clone(),
                        AttributeStorage::Single(inner) => match &**inner {
                            AttributeStorage::Float(v) => {
                                vec![v.first().copied().unwrap_or(0.0); mesh.verts.len()]
                            }
                            _ => {
                                return Err(format!(
                                    "[CHECK] SampleIndex '{node_id}': source attribute must be Float or Single(Float)"
                                ))
                            }
                        },
                        _ => {
                            return Err(format!(
                                "[CHECK] SampleIndex '{node_id}': source attribute must be Float storage"
                            ))
                        }
                    }
                };
                if source_values.is_empty() {
                    return Err(format!(
                        "[CHECK] SampleIndex '{node_id}': source attribute '{source_attribute}' is empty"
                    ));
                }
                let normals = vertex_normals(&mesh);
                let islands = compute_island_ids(&mesh);
                let neighbors = compute_neighbor_info(&mesh);
                let topology = std::sync::Arc::new(MeshTopology::from_mesh(&mesh));
                let dest_values: Vec<f64> = mesh
                    .verts
                    .iter()
                    .enumerate()
                    .map(|(i, pos)| {
                        let ctx = FieldContext {
                            index: i,
                            count: mesh.verts.len(),
                            pos: *pos,
                            normal: normals[i],
                            seed: 0,
                            id: i as i64,
                            island_id: islands[i] as i64,
                            neighbor_count: neighbors.vert_counts[i] as f64,
                            is_boundary: neighbors.vert_boundary[i],
                            topology: Some(topology.clone()),
                            ..Default::default()
                        };
                        let idx = index_field.eval(&ctx).round() as i64;
                        let clamped = idx.clamp(0, source_values.len().saturating_sub(1) as i64) as usize;
                        source_values[clamped]
                    })
                    .collect();
                attributes.set(
                    &mesh,
                    0,
                    NamedAttribute::new(
                        dest_attribute.clone(),
                        AttributeDomain::Point,
                        AttributeStorage::Float(dest_values),
                    ),
                )?;
                attributed_mesh_out(mesh, attributes)
            })
}

pub(super) fn eval_evaluate_at_index(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::EvaluateAtIndex { input,
                dest_attribute,
                domain,
                index_field,
                value_field,
                clamp, } = kind else { unreachable!() };
    Ok(    {
                let (mesh, mut attributes) = match graph.eval_node(input, external, visiting, cache)? {
                    GeoValue::Attributed { mut mesh, mut attributes } => {
                        let mut merged = mesh.named_attributes.clone();
                        merged.merge_from(&attributes);
                        mesh.named_attributes = merged.clone();
                        attributes = merged;
                        (mesh, attributes)
                    }
                    other => {
                        let m = GeometryNodeGraph::coerce_to_mesh(other)?;
                        let a = m.named_attributes.clone();
                        (m, a)
                    }
                };
                let dom = geometry_set_ops::parse_domain(domain).map_err(|e| {
                    format!("[CHECK] EvaluateAtIndex '{node_id}': {e}")
                })?;
                let set = crate::core::model::geometry_set::GeometrySet::with_mesh(mesh.clone());
                let values = geometry_set_ops::evaluate_at_index(
                    &set,
                    dom,
                    index_field,
                    value_field,
                    *clamp,
                )
                .map_err(|e| format!("[CHECK] EvaluateAtIndex '{node_id}': {e}"))?;
                attributes.set(
                    &mesh,
                    0,
                    NamedAttribute::new(
                        dest_attribute.clone(),
                        dom,
                        AttributeStorage::Float(values),
                    ),
                )?;
                attributed_mesh_out(mesh, attributes)
            })
}

pub(super) fn eval_sample_index(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::SampleIndex { input,
                geometry,
                dest_attribute,
                domain,
                index_field,
                value_field,
                clamp, } = kind else { unreachable!() };
    Ok(    {
                let (mesh, mut attributes) = match graph.eval_node(input, external, visiting, cache)? {
                    GeoValue::Attributed { mut mesh, mut attributes } => {
                        let mut merged = mesh.named_attributes.clone();
                        merged.merge_from(&attributes);
                        mesh.named_attributes = merged.clone();
                        attributes = merged;
                        (mesh, attributes)
                    }
                    other => {
                        let m = GeometryNodeGraph::coerce_to_mesh(other)?;
                        let a = m.named_attributes.clone();
                        (m, a)
                    }
                };
                let (src_mesh, _) = match graph.eval_node(geometry, external, visiting, cache)? {
                    GeoValue::Attributed { mesh, attributes } => (mesh, attributes),
                    other => (GeometryNodeGraph::coerce_to_mesh(other)?, GeometryAttributes::new()),
                };
                let dom = geometry_set_ops::parse_domain(domain).map_err(|e| {
                    format!("[CHECK] SampleIndex '{node_id}': {e}")
                })?;
                let dst_set =
                    crate::core::model::geometry_set::GeometrySet::with_mesh(mesh.clone());
                let src_set =
                    crate::core::model::geometry_set::GeometrySet::with_mesh(src_mesh);
                let values = geometry_set_ops::sample_index(
                    &dst_set,
                    &src_set,
                    dom,
                    index_field,
                    value_field,
                    *clamp,
                )
                .map_err(|e| format!("[CHECK] SampleIndex '{node_id}': {e}"))?;
                attributes.set(
                    &mesh,
                    0,
                    NamedAttribute::new(
                        dest_attribute.clone(),
                        dom,
                        AttributeStorage::Float(values),
                    ),
                )?;
                attributed_mesh_out(mesh, attributes)
            })
}

pub(super) fn eval_store_vector_attribute(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::StoreVectorAttribute { input,
                name,
                domain,
                value_field, } = kind else { unreachable!() };
    Ok(    {
                let (mesh, mut attributes) =
                    graph.eval_mesh_attributed(input, external, visiting, cache)?;
                let dom = geometry_set_ops::parse_domain(domain)
                    .map_err(|e| format!("[CHECK] StoreVectorAttribute '{node_id}': {e}"))?;
                let set = crate::core::model::geometry_set::GeometrySet::with_mesh(mesh.clone());
                let values = geometry_set_ops::evaluate_vector_on_domain(
                    &set, "mesh", dom, value_field, 0,
                )
                .map_err(|e| format!("[CHECK] StoreVectorAttribute '{node_id}': {e}"))?;
                attributes.set(
                    &mesh,
                    0,
                    NamedAttribute::new(name.clone(), dom, AttributeStorage::Float3(values)),
                )?;
                attributed_mesh_out(mesh, attributes)
            })
}

pub(super) fn eval_store_color_attribute(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::StoreColorAttribute { input,
                name,
                domain,
                value_field, } = kind else { unreachable!() };
    Ok(    {
                let (mesh, mut attributes) =
                    graph.eval_mesh_attributed(input, external, visiting, cache)?;
                let dom = geometry_set_ops::parse_domain(domain)
                    .map_err(|e| format!("[CHECK] StoreColorAttribute '{node_id}': {e}"))?;
                let set = crate::core::model::geometry_set::GeometrySet::with_mesh(mesh.clone());
                let values = geometry_set_ops::evaluate_color_on_domain(
                    &set, "mesh", dom, value_field, 0,
                )
                .map_err(|e| format!("[CHECK] StoreColorAttribute '{node_id}': {e}"))?;
                let colors: Vec<[f32; 4]> = values
                    .iter()
                    .map(|c| [c[0] as f32, c[1] as f32, c[2] as f32, c[3] as f32])
                    .collect();
                attributes.set(
                    &mesh,
                    0,
                    NamedAttribute::new(name.clone(), dom, AttributeStorage::Color(colors)),
                )?;
                attributed_mesh_out(mesh, attributes)
            })
}

pub(super) fn eval_store_rotation_attribute(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::StoreRotationAttribute { input,
                name,
                domain,
                value_field, } = kind else { unreachable!() };
    Ok(    {
                let (mesh, mut attributes) =
                    graph.eval_mesh_attributed(input, external, visiting, cache)?;
                let dom = geometry_set_ops::parse_domain(domain)
                    .map_err(|e| format!("[CHECK] StoreRotationAttribute '{node_id}': {e}"))?;
                let set = crate::core::model::geometry_set::GeometrySet::with_mesh(mesh.clone());
                let values = geometry_set_ops::evaluate_rotation_on_domain(
                    &set, "mesh", dom, value_field, 0,
                )
                .map_err(|e| format!("[CHECK] StoreRotationAttribute '{node_id}': {e}"))?;
                attributes.set(
                    &mesh,
                    0,
                    NamedAttribute::new(name.clone(), dom, AttributeStorage::Quaternion(values)),
                )?;
                attributed_mesh_out(mesh, attributes)
            })
}

pub(super) fn eval_set_position_vector(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::SetPositionVector { input,
                offset_field,
                selection_field, } = kind else { unreachable!() };
    match graph.eval_node(input, external, visiting, cache)? {
        GeoValue::Curve(mut pts) => {
            let count = pts.len();
            for i in 0..count {
                let ctx = FieldContext { index: i, count, pos: pts[i], normal: Vec3::Z, ..Default::default() };
                if selection_field.as_ref().map(|f| f.eval(&ctx) > 0.5).unwrap_or(true) {
                    pts[i] = pts[i] + offset_field.eval_vec(&ctx);
                }
            }
            return Ok(GeoValue::Curve(pts));
        }
        GeoValue::AttributedCurve { mut points, handles_left, handles_right, spline_type, attributes } => {
            let count = points.len();
            for i in 0..count {
                let ctx = FieldContext { index: i, count, pos: points[i], normal: Vec3::Z, ..Default::default() };
                if selection_field.as_ref().map(|f| f.eval(&ctx) > 0.5).unwrap_or(true) {
                    points[i] = points[i] + offset_field.eval_vec(&ctx);
                }
            }
            return Ok(GeoValue::AttributedCurve { points, handles_left, handles_right, spline_type, attributes });
        }
        GeoValue::GreasePencil(mut gp) => {
            let total: usize = gp.strokes.iter().map(|s| s.points.len()).sum();
            let mut global = 0usize;
            for stroke in &mut gp.strokes {
                for p in &mut stroke.points {
                    let ctx = FieldContext { index: global, count: total, pos: *p, normal: Vec3::Z, ..Default::default() };
                    global += 1;
                    if selection_field.as_ref().map(|f| f.eval(&ctx) > 0.5).unwrap_or(true) {
                        *p = *p + offset_field.eval_vec(&ctx);
                    }
                }
            }
            return Ok(GeoValue::GreasePencil(gp));
        }
        other => {
            let (mut mesh, attributes) = extract_mesh_attrs(other)?;
            let set = crate::core::model::geometry_set::GeometrySet::with_mesh(mesh.clone());
            let offsets = geometry_set_ops::evaluate_vector_on_domain(
                &set,
                "mesh",
                AttributeDomain::Point,
                offset_field,
                0,
            )
            .map_err(|e| format!("[CHECK] SetPositionVector '{node_id}': {e}"))?;
            let selections: Option<Vec<f64>> = match selection_field {
                Some(sel) => Some(
                    geometry_set_ops::evaluate_on_domain(
                        &set,
                        "mesh",
                        AttributeDomain::Point,
                        sel,
                        0,
                    )
                    .map_err(|e| format!("[CHECK] SetPositionVector '{node_id}': {e}"))?,
                ),
                None => None,
            };
            for (i, off) in offsets.iter().enumerate() {
                let selected = selections
                    .as_ref()
                    .map(|s| s.get(i).copied().unwrap_or(0.0) > 0.5)
                    .unwrap_or(true);
                if selected && i < mesh.verts.len() {
                    mesh.verts[i] = mesh.verts[i] + *off;
                }
            }
            Ok(attributed_mesh_out(mesh, attributes))
        }
    }
}

pub(super) fn eval_field_average(
    graph: &GeometryNodeGraph,
    _node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::FieldAverage { input, field } = kind else { unreachable!() };
    Ok(    {
                GeoValue::Float(reduce_field_over_mesh(
                    graph,
                    input,
                    field,
                    external,
                    visiting,
                    cache,
                    FieldReduction::Average,
                )?)
            })
}

pub(super) fn eval_field_min(
    graph: &GeometryNodeGraph,
    _node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::FieldMin { input, field } = kind else { unreachable!() };
    Ok(    {
                GeoValue::Float(reduce_field_over_mesh(
                    graph,
                    input,
                    field,
                    external,
                    visiting,
                    cache,
                    FieldReduction::Min,
                )?)
            })
}

pub(super) fn eval_field_max(
    graph: &GeometryNodeGraph,
    _node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::FieldMax { input, field } = kind else { unreachable!() };
    Ok(    {
                GeoValue::Float(reduce_field_over_mesh(
                    graph,
                    input,
                    field,
                    external,
                    visiting,
                    cache,
                    FieldReduction::Max,
                )?)
            })
}
