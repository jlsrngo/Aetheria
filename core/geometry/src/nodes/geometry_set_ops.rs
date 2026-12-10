//! GeometrySet-level node operations (`geometry::nodes::geometry_set_ops`, parity G5) —
//! the operations behind Blender's *Evaluate on Domain*, *Store Named Attribute*,
//! *Transfer Attributes*, *Set Position*, *Delete Geometry*, and *Distribute Points on
//! Faces* nodes, evaluated directly on [`GeometrySet`] components (mesh / pointcloud /
//! curve / instance attributes) with [`super::FieldExpr`] fields.

use crate::core::attributes::{AttributeDomain, AttributeStorage, GeometryAttributes, NamedAttribute};
use crate::core::math::Vec3;
use crate::core::mesh::PolyMesh;
use crate::core::model::geometry_set::GeometrySet;
use crate::core::model::pointcloud::PointCloud;

use super::{
    compute_island_ids, compute_neighbor_info, curve_int_attribute, distribute_points_on_mesh,
    face_centroid_normal, vertex_normals, ColorFieldExpr, CurveTopology, FieldContext, FieldExpr,
    MeshTopology, RotationFieldExpr, VectorFieldExpr,
};

/// Builds curve topology for a set from its splines plus the `spline_type`
/// (Curve domain) and `handle_type_left/right` (Point domain) attributes
/// when present (parity G33).
fn curve_topology_of(set: &GeometrySet) -> CurveTopology {
    let total_points: usize = set.curves.iter().map(|c| c.len()).sum();
    let type_codes = curve_int_attribute(&set.curve_attributes, "spline_type", set.curves.len(), 0);
    let left_codes = curve_int_attribute(&set.curve_attributes, "handle_type_left", total_points, 0);
    let right_codes =
        curve_int_attribute(&set.curve_attributes, "handle_type_right", total_points, 0);
    CurveTopology::with_types(&set.curves, type_codes, left_codes, right_codes)
}

pub(super) fn parse_domain(text: &str) -> Result<AttributeDomain, String> {
    match text.trim().to_ascii_lowercase().as_str() {
        "point" => Ok(AttributeDomain::Point),
        "edge" => Ok(AttributeDomain::Edge),
        "face" => Ok(AttributeDomain::Face),
        "facecorner" | "corner" | "face_corner" => Ok(AttributeDomain::FaceCorner),
        "curve" => Ok(AttributeDomain::Curve),
        "instance" => Ok(AttributeDomain::Instance),
        other => Err(format!("[CHECK] Unknown attribute domain '{other}'")),
    }
}

pub(super) fn face_area_of(mesh: &PolyMesh, face_idx: usize) -> f64 {
    let face = &mesh.faces[face_idx];
    let mut acc = Vec3::ZERO;
    let n = face.verts.len();
    for i in 0..n {
        acc = acc + mesh.verts[face.verts[i]].cross(mesh.verts[face.verts[(i + 1) % n]]);
    }
    acc.len() * 0.5
}

pub(super) fn face_is_planar(mesh: &PolyMesh, face_idx: usize, centroid: Vec3, normal: Vec3) -> bool {
    let face = &mesh.faces[face_idx];
    let mut max_dist = 0.0f64;
    for &vi in &face.verts {
        max_dist = max_dist.max((mesh.verts[vi] - centroid).dot(normal).abs());
    }
    max_dist <= 1e-4
}

pub(super) fn edge_dihedrals_deg(mesh: &PolyMesh, edges: &[(usize, usize)]) -> Vec<f64> {
    use std::collections::BTreeMap;
    let mut by_edge: BTreeMap<(usize, usize), Vec<usize>> = BTreeMap::new();
    for (fi, face) in mesh.faces.iter().enumerate() {
        let n = face.verts.len();
        for i in 0..n {
            let a = face.verts[i];
            let b = face.verts[(i + 1) % n];
            let key = if a < b { (a, b) } else { (b, a) };
            by_edge.entry(key).or_default().push(fi);
        }
    }
    edges
        .iter()
        .map(|key| {
            let faces = by_edge.get(key).cloned().unwrap_or_default();
            if faces.len() < 2 {
                return 0.0;
            }
            let n1 = face_centroid_normal(mesh, faces[0]).1;
            let n2 = face_centroid_normal(mesh, faces[1]).1;
            n1.dot(n2).clamp(-1.0, 1.0).acos().to_degrees()
        })
        .collect()
}

/// Builds the evaluation context of every element of one component under
/// `domain` (shared by the scalar/vector/color/rotation evaluators, G32).
fn domain_contexts(
    set: &GeometrySet,
    component: &str,
    domain: AttributeDomain,
    seed: u64,
) -> Result<Vec<FieldContext>, String> {
    match (component, domain) {
        ("mesh", AttributeDomain::Point) => {
            let mesh = set.mesh.as_ref().ok_or("[CHECK] Geometry set has no mesh component")?;
            let normals = vertex_normals(mesh);
            let islands = compute_island_ids(mesh);
            let neighbors = compute_neighbor_info(mesh);
            let topology = std::sync::Arc::new(MeshTopology::from_mesh(mesh));
            Ok(mesh
                .verts
                .iter()
                .enumerate()
                .map(|(i, pos)| {
                    FieldContext {
                        index: i,
                        count: mesh.verts.len(),
                        pos: *pos,
                        normal: normals[i],
                        seed,
                        id: i as i64,
                        island_id: islands[i] as i64,
                        neighbor_count: neighbors.vert_counts[i] as f64,
                        is_boundary: neighbors.vert_boundary[i],
                        topology: Some(topology.clone()),
                    ..Default::default() }
                })
                .collect())
        }
        ("mesh", AttributeDomain::Face) => {
            let mesh = set.mesh.as_ref().ok_or("[CHECK] Geometry set has no mesh component")?;
            let neighbors = compute_neighbor_info(mesh);
            let topology = std::sync::Arc::new(MeshTopology::from_mesh(mesh));
            Ok((0..mesh.faces.len())
                .map(|fi| {
                    let (centroid, normal) = face_centroid_normal(mesh, fi);
                    let uv0 = mesh.faces[fi].uvs.first().copied().unwrap_or([0.0, 0.0]);
                    FieldContext {
                        index: fi,
                        count: mesh.faces.len(),
                        pos: centroid,
                        normal,
                        seed,
                        face_area: face_area_of(mesh, fi),
                        is_planar: face_is_planar(mesh, fi, centroid, normal),
                        material_index: mesh.faces[fi].mat_id as i64,
                        neighbor_count: neighbors.face_counts[fi] as f64,
                        is_boundary: neighbors.face_boundary[fi],
                        id: fi as i64,
                        uv: [uv0[0] as f64, uv0[1] as f64],
                        topology: Some(topology.clone()),
                    ..Default::default() }
                })
                .collect())
        }
        ("mesh", AttributeDomain::Edge) => {
            let mesh = set.mesh.as_ref().ok_or("[CHECK] Geometry set has no mesh component")?;
            let normals = vertex_normals(mesh);
            let edges = crate::core::attributes::mesh_edge_list(mesh);
            let dihedrals = edge_dihedrals_deg(mesh, &edges);
            let neighbors = compute_neighbor_info(mesh);
            let topology = std::sync::Arc::new(MeshTopology::from_mesh(mesh));
            Ok(edges
                .iter()
                .enumerate()
                .map(|(ei, &(a, b))| {
                    FieldContext {
                        index: ei,
                        count: edges.len(),
                        pos: (mesh.verts[a] + mesh.verts[b]) * 0.5,
                        normal: (normals[a] + normals[b]) * 0.5,
                        seed,
                        edge_angle_deg: dihedrals[ei],
                        neighbor_count: neighbors.edge_counts[ei] as f64,
                        is_boundary: neighbors.edge_boundary[ei],
                        id: ei as i64,
                        topology: Some(topology.clone()),
                    ..Default::default() }
                })
                .collect())
        }
        ("mesh", AttributeDomain::FaceCorner) => {
            let mesh = set.mesh.as_ref().ok_or("[CHECK] Geometry set has no mesh component")?;
            let normals = vertex_normals(mesh);
            let neighbors = compute_neighbor_info(mesh);
            let topology = std::sync::Arc::new(MeshTopology::from_mesh(mesh));
            let total: usize = mesh.faces.iter().map(|f| f.verts.len()).sum();
            let mut out = Vec::with_capacity(total);
            let mut corner = 0usize;
            for (fi, face) in mesh.faces.iter().enumerate() {
                let (centroid, normal) = face_centroid_normal(mesh, fi);
                let area = face_area_of(mesh, fi);
                let planar = face_is_planar(mesh, fi, centroid, normal);
                for (ci, &vi) in face.verts.iter().enumerate() {
                    let uv_c = face.uvs.get(ci).copied().unwrap_or([0.0, 0.0]);
                    out.push(FieldContext {
                        index: corner,
                        count: total,
                        pos: mesh.verts[vi],
                        normal: normals[vi],
                        seed,
                        face_area: area,
                        is_planar: planar,
                        material_index: face.mat_id as i64,
                        neighbor_count: neighbors.face_counts[fi] as f64,
                        is_boundary: neighbors.face_boundary[fi],
                        id: corner as i64,
                        uv: [uv_c[0] as f64, uv_c[1] as f64],
                        corner_index: corner as i64,
                        topology: Some(topology.clone()),
                    ..Default::default() });
                    corner += 1;
                }
            }
            Ok(out)
        }
        ("pointcloud", AttributeDomain::Point) => {
            let pc = set
                .pointcloud
                .as_ref()
                .ok_or("[CHECK] Geometry set has no pointcloud component")?;
            Ok(pc
                .positions
                .iter()
                .enumerate()
                .map(|(i, pos)| {
                    FieldContext {
                        index: i,
                        count: pc.positions.len(),
                        pos: *pos,
                        normal: Vec3::Z,
                        seed,
                    ..Default::default() }
                })
                .collect())
        }
        ("curve", AttributeDomain::Point) => {
            let topo = std::sync::Arc::new(curve_topology_of(set));
            let parent = FieldContext {
                seed,
                curve_topology: Some(topo.clone()),
                ..Default::default()
            };
            Ok((0..topo.positions.len())
                .map(|gi| topo.point_context(gi, &parent))
                .collect())
        }
        ("curve", AttributeDomain::Curve) => {
            let topo = std::sync::Arc::new(curve_topology_of(set));
            let parent = FieldContext {
                seed,
                curve_topology: Some(topo.clone()),
                ..Default::default()
            };
            Ok((0..topo.spline_count())
                .map(|si| topo.curve_context(si, &parent))
                .collect())
        }
        ("instance", AttributeDomain::Instance) => Ok(set
            .instances
            .iter()
            .enumerate()
            .map(|(i, inst)| {
                FieldContext {
                    index: i,
                    count: set.instances.len(),
                    pos: inst.translation,
                    normal: Vec3::Z,
                    seed,
                ..Default::default() }
            })
            .collect()),
        (comp, dom) => Err(format!(
            "[CHECK] Cannot evaluate domain {dom:?} on component '{comp}'"
        )),
    }
}

/// Evaluates `field` over one component under `domain`, returning Float values.
pub fn evaluate_on_domain(
    set: &GeometrySet,
    component: &str,
    domain: AttributeDomain,
    field: &FieldExpr,
    seed: u64,
) -> Result<Vec<f64>, String> {
    Ok(domain_contexts(set, component, domain, seed)?
        .iter()
        .map(|ctx| field.eval(ctx))
        .collect())
}

/// Evaluates a vector field over one component under `domain` (G32).
pub fn evaluate_vector_on_domain(
    set: &GeometrySet,
    component: &str,
    domain: AttributeDomain,
    field: &VectorFieldExpr,
    seed: u64,
) -> Result<Vec<Vec3>, String> {
    Ok(domain_contexts(set, component, domain, seed)?
        .iter()
        .map(|ctx| field.eval_vec(ctx))
        .collect())
}

/// Evaluates a color field over one component under `domain` (G32).
pub fn evaluate_color_on_domain(
    set: &GeometrySet,
    component: &str,
    domain: AttributeDomain,
    field: &ColorFieldExpr,
    seed: u64,
) -> Result<Vec<[f64; 4]>, String> {
    Ok(domain_contexts(set, component, domain, seed)?
        .iter()
        .map(|ctx| field.eval_color(ctx))
        .collect())
}

/// Evaluates a rotation field over one component under `domain` (G32).
pub fn evaluate_rotation_on_domain(
    set: &GeometrySet,
    component: &str,
    domain: AttributeDomain,
    field: &RotationFieldExpr,
    seed: u64,
) -> Result<Vec<[f64; 4]>, String> {
    Ok(domain_contexts(set, component, domain, seed)?
        .iter()
        .map(|ctx| field.eval_rotation(ctx))
        .collect())
}

/// Gathers `value_field` evaluated on the source mesh at per-element indices
/// evaluated on the destination mesh (Blender *Sample Index* / *Evaluate at
/// Index*). Out-of-range indices yield `0.0`, or clamp to the valid range
/// when `clamp` is set (Blender's `clamp` option). An empty source domain is
/// a `[CHECK]` error, matching the field-reduction nodes.
pub fn sample_index(
    dst: &GeometrySet,
    src: &GeometrySet,
    domain: AttributeDomain,
    index_field: &FieldExpr,
    value_field: &FieldExpr,
    clamp: bool,
) -> Result<Vec<f64>, String> {
    let src_values = evaluate_on_domain(src, "mesh", domain, value_field, 0)?;
    if src_values.is_empty() {
        return Err("[CHECK] Sample Index source domain is empty".into());
    }
    let indices = evaluate_on_domain(dst, "mesh", domain, index_field, 0)?;
    Ok(indices
        .iter()
        .map(|&idx| {
            let raw = idx.round() as i64;
            if clamp {
                let clamped = raw.clamp(0, src_values.len() as i64 - 1);
                src_values[clamped as usize]
            } else if raw >= 0 && (raw as usize) < src_values.len() {
                src_values[raw as usize]
            } else {
                0.0
            }
        })
        .collect())
}

/// Same-mesh gather (Blender *Evaluate at Index*): `value_field` at
/// `index_field` indices, both evaluated on `set` under `domain`.
pub fn evaluate_at_index(
    set: &GeometrySet,
    domain: AttributeDomain,
    index_field: &FieldExpr,
    value_field: &FieldExpr,
    clamp: bool,
) -> Result<Vec<f64>, String> {
    sample_index(set, set, domain, index_field, value_field, clamp)
}

/// Stores a field evaluation as a named attribute on one component (Store Named Attribute).
pub fn store_named_attribute(
    set: &mut GeometrySet,
    component: &str,
    name: &str,
    domain_text: &str,
    field: &FieldExpr,
) -> Result<(), String> {
    let domain = parse_domain(domain_text)?;
    let values = evaluate_on_domain(set, component, domain, field, 0)?;
    let attribute = NamedAttribute::new(name.to_string(), domain, AttributeStorage::Float(values));
    match component {
        "mesh" => set.set_mesh_attribute(attribute),
        "pointcloud" => set.set_pointcloud_attribute(attribute),
        "curve" => set.set_curve_attribute(attribute),
        "instance" => set.set_instance_attribute(attribute),
        other => Err(format!("[CHECK] Unknown geometry component '{other}'")),
    }
}

/// Statistics (min, max, mean, count) of a Float attribute (Blender Attribute Statistic node).
pub fn attribute_statistic(
    attrs: &GeometryAttributes,
    name: &str,
) -> Result<(f64, f64, f64, usize), String> {
    let attr = attrs
        .get(name)
        .ok_or_else(|| format!("[CHECK] Unknown attribute '{name}'"))?;
    let AttributeStorage::Float(values) = &attr.storage else {
        return Err(format!("[CHECK] Attribute '{name}' is not Float storage"));
    };
    if values.is_empty() {
        return Err(format!("[CHECK] Attribute '{name}' is empty"));
    }
    let min = values.iter().copied().fold(f64::INFINITY, f64::min);
    let max = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let mean: f64 = values.iter().sum::<f64>() / values.len() as f64;
    Ok((min, max, mean, values.len()))
}

/// Stores a field as the point-domain `radius` curve attribute (Blender Set Curve Radius).
pub fn set_curve_radius(set: &mut GeometrySet, field: &FieldExpr) -> Result<(), String> {
    let values = evaluate_on_domain(set, "curve", AttributeDomain::Point, field, 0)?;
    set.set_curve_attribute(NamedAttribute::new(
        "radius",
        AttributeDomain::Point,
        AttributeStorage::Float(values),
    ))
}

/// Stores a field as the point-domain `tilt` curve attribute (Blender Set Curve Tilt).
pub fn set_curve_tilt(set: &mut GeometrySet, field: &FieldExpr) -> Result<(), String> {
    let values = evaluate_on_domain(set, "curve", AttributeDomain::Point, field, 0)?;
    set.set_curve_attribute(NamedAttribute::new(
        "tilt",
        AttributeDomain::Point,
        AttributeStorage::Float(values),
    ))
}

/// Arc length of every spline in the set (Blender Curve Length per-spline values).
pub fn curve_spline_lengths(set: &GeometrySet) -> Vec<f64> {
    set.curves
        .iter()
        .map(|spline| {
            spline.windows(2).map(|w| (w[1] - w[0]).len()).sum::<f64>()
        })
        .collect()
}

/// Stores per-spline arc lengths as the Curve-domain `length` attribute.
pub fn store_curve_lengths(set: &mut GeometrySet) -> Result<(), String> {
    let lengths = curve_spline_lengths(set);
    set.set_curve_attribute(NamedAttribute::new(
        "length",
        AttributeDomain::Curve,
        AttributeStorage::Float(lengths),
    ))
}

/// Spline type codes of the set's curves (0=Poly default; Blender Spline Type
/// materialized as the Curve-domain `spline_type` Int attribute, parity G33).
pub fn curve_spline_types(set: &GeometrySet) -> Vec<i64> {
    curve_int_attribute(&set.curve_attributes, "spline_type", set.curves.len(), 0)
}

/// Stores per-spline type codes (0=Poly, 1=Bezier, 2=Nurbs) as the
/// Curve-domain `spline_type` attribute; length must match the spline count.
pub fn set_curve_spline_types(
    set: &mut GeometrySet,
    type_codes: &[i64],
) -> Result<(), String> {
    if type_codes.len() != set.curves.len() {
        return Err(format!(
            "[CHECK] set_curve_spline_types needs {} codes (one per spline), got {}",
            set.curves.len(),
            type_codes.len()
        ));
    }
    set.set_curve_attribute(NamedAttribute::new(
        "spline_type",
        AttributeDomain::Curve,
        AttributeStorage::Int(type_codes.to_vec()),
    ))
}

/// Endpoint selection over all curve points (Blender Endpoint Selection with
/// constant sizes): first `start_size` and last `end_size` points per spline.
pub fn curve_endpoint_selection(set: &GeometrySet, start_size: i64, end_size: i64) -> Vec<f64> {
    let field = FieldExpr::EndpointSelection {
        start_size: Box::new(FieldExpr::Const {
            value: start_size as f64,
        }),
        end_size: Box::new(FieldExpr::Const {
            value: end_size as f64,
        }),
    };
    evaluate_on_domain(set, "curve", AttributeDomain::Point, &field, 0)
        .unwrap_or_default()
}

/// Copies a named attribute from `src` to `dst` (same component), validating counts
/// against the destination topology (Transfer Attributes node, same-topology case).
pub fn transfer_attribute(
    dst: &mut GeometrySet,
    src: &GeometrySet,
    component: &str,
    name: &str,
) -> Result<(), String> {
    let source_attrs: &GeometryAttributes = match component {
        "mesh" => &src.mesh_attributes,
        "pointcloud" => &src.pointcloud_attributes,
        "curve" => &src.curve_attributes,
        "instance" => &src.instance_attributes,
        other => return Err(format!("[CHECK] Unknown geometry component '{other}'")),
    };
    let attribute = source_attrs
        .get(name)
        .cloned()
        .ok_or_else(|| format!("[CHECK] Source component '{component}' has no attribute '{name}'"))?;
    match component {
        "mesh" => dst.set_mesh_attribute(attribute),
        "pointcloud" => dst.set_pointcloud_attribute(attribute),
        "curve" => dst.set_curve_attribute(attribute),
        "instance" => dst.set_instance_attribute(attribute),
        _ => unreachable!(),
    }
}

/// Displaces mesh vertices along normals by a field (Set Position node on a GeometrySet,
/// preserving mesh attributes).
pub fn set_position_on_mesh(
    set: &mut GeometrySet,
    offset_field: &FieldExpr,
    selection_field: Option<&FieldExpr>,
) -> Result<(), String> {
    let Some(mesh) = set.mesh.as_mut() else {
        return Err("[CHECK] Geometry set has no mesh component".into());
    };
    let normals = vertex_normals(mesh);
    let islands = compute_island_ids(mesh);
    let neighbors = compute_neighbor_info(mesh);
    let topology = std::sync::Arc::new(MeshTopology::from_mesh(mesh));
    let count = mesh.verts.len();
    for i in 0..count {
        let ctx = FieldContext {
            index: i,
            count,
            pos: mesh.verts[i],
            normal: normals[i],
            seed: 0,
            id: i as i64,
            island_id: islands[i] as i64,
            neighbor_count: neighbors.vert_counts[i] as f64,
            is_boundary: neighbors.vert_boundary[i],
            topology: Some(topology.clone()),
        ..Default::default() };
        let selected = selection_field.map(|f| f.eval(&ctx) > 0.5).unwrap_or(true);
        if selected {
            mesh.verts[i] = mesh.verts[i] + normals[i] * offset_field.eval(&ctx);
        }
    }
    Ok(())
}

/// Deletes mesh faces by centroid selection field (Delete Geometry node; mesh attributes
/// are dropped because their counts changed, other components untouched).
pub fn delete_geometry_faces(
    set: &mut GeometrySet,
    selection_field: &FieldExpr,
    invert: bool,
) -> Result<(), String> {
    let Some(mesh) = set.mesh.as_mut() else {
        return Err("[CHECK] Geometry set has no mesh component".into());
    };
    let mut remap: std::collections::BTreeMap<usize, usize> = std::collections::BTreeMap::new();
    let mut verts: Vec<Vec3> = Vec::new();
    let mut faces = Vec::new();
    let topology = std::sync::Arc::new(MeshTopology::from_mesh(mesh));
    for (fi, face) in mesh.faces.iter().enumerate() {
        let (centroid, normal) = face_centroid_normal(mesh, fi);
        let ctx = FieldContext {
            index: fi,
            count: mesh.faces.len(),
            pos: centroid,
            normal,
            seed: 0,
            face_area: face_area_of(mesh, fi),
            is_planar: face_is_planar(mesh, fi, centroid, normal),
            material_index: face.mat_id as i64,
            id: fi as i64,
            topology: Some(topology.clone()),
        ..Default::default() };
        let selected = selection_field.eval(&ctx) > 0.5;
        if selected != invert {
            continue; // selected (xor invert) faces are deleted
        }
        let mut nf = face.clone();
        nf.verts = face
            .verts
            .iter()
            .map(|&vi| {
                let next = verts.len();
                *remap.entry(vi).or_insert_with(|| {
                    verts.push(mesh.verts[vi]);
                    next
                })
            })
            .collect();
        faces.push(nf);
    }
    mesh.verts = verts;
    mesh.faces = faces;
    set.mesh_attributes = GeometryAttributes::new();
    Ok(())
}

/// Distributes points on mesh faces into a pointcloud component (Distribute Points on Faces).
pub fn distribute_points_on_faces_to_pointcloud(
    mesh: &PolyMesh,
    count: usize,
    seed: u64,
    density_field: Option<&FieldExpr>,
) -> PointCloud {
    let samples = distribute_points_on_mesh(mesh, count, seed, density_field);
    PointCloud {
        positions: samples.iter().map(|s| s.pos).collect(),
        colors: Vec::new(),
        radii: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::model::geometry_set::GeometrySet;
    use crate::core::model::primitives::make_box;

    fn box_set() -> GeometrySet {
        GeometrySet::with_mesh(make_box(2.0, 2.0, 2.0, 1))
    }

    #[test]
    fn store_evaluate_transfer_and_set_position_on_set() {
        let mut set = box_set();
        store_named_attribute(&mut set, "mesh", "px", "point", &FieldExpr::PosX).unwrap();
        let attr = set.mesh_attributes.get("px").unwrap();
        assert_eq!(attr.domain, AttributeDomain::Point);
        assert_eq!(attr.storage.len(), set.mesh.as_ref().unwrap().verts.len());

        // Evaluate on Face domain from PosX: face values are centroid x coordinates.
        let face_vals = evaluate_on_domain(&set, "mesh", AttributeDomain::Face, &FieldExpr::PosX, 0).unwrap();
        assert_eq!(face_vals.len(), set.mesh.as_ref().unwrap().faces.len());

        // Transfer to an identical-topology clone validates and copies.
        let mut dst = box_set();
        transfer_attribute(&mut dst, &set, "mesh", "px").unwrap();
        assert!(dst.mesh_attributes.get("px").is_some());
        assert!(transfer_attribute(&mut dst, &set, "mesh", "missing").is_err());

        // SetPosition grows the box along normals.
        let before_max = set.mesh.as_ref().unwrap().verts.iter().map(|v| v.x).fold(f64::NEG_INFINITY, f64::max);
        set_position_on_mesh(&mut set, &FieldExpr::Const { value: 0.25 }, None).unwrap();
        let after_max = set.mesh.as_ref().unwrap().verts.iter().map(|v| v.x).fold(f64::NEG_INFINITY, f64::max);
        assert!(after_max > before_max + 0.1, "before={before_max} after={after_max}");
        // Attributes survive position-only edits.
        assert!(set.mesh_attributes.get("px").is_some());
    }

    #[test]
    fn input_fields_face_area_planar_edge_angle_id_material() {
        let set = box_set();
        let areas = evaluate_on_domain(&set, "mesh", AttributeDomain::Face, &FieldExpr::FaceArea, 0).unwrap();
        assert_eq!(areas.len(), 6);
        assert!(areas.iter().all(|a| (a - 4.0).abs() < 1e-6), "box faces area 4: {areas:?}");

        let planar = evaluate_on_domain(&set, "mesh", AttributeDomain::Face, &FieldExpr::IsPlanar, 0).unwrap();
        assert!(planar.iter().all(|v| *v == 1.0));

        let mats = evaluate_on_domain(&set, "mesh", AttributeDomain::Face, &FieldExpr::MaterialIndex, 0).unwrap();
        assert!(mats.iter().all(|v| *v == 0.0));

        let angles = evaluate_on_domain(&set, "mesh", AttributeDomain::Edge, &FieldExpr::EdgeAngle, 0).unwrap();
        assert_eq!(angles.len(), 12);
        assert!(angles.iter().all(|a| (a - 90.0).abs() < 1e-3), "box dihedral 90deg: {angles:?}");

        let ids = evaluate_on_domain(&set, "mesh", AttributeDomain::Point, &FieldExpr::Id, 0).unwrap();
        assert_eq!(ids.len(), set.mesh.as_ref().unwrap().verts.len());
        assert_eq!(ids[0], 0.0);
        assert_eq!(ids[ids.len() - 1], (ids.len() - 1) as f64);

        // Topology fields on the closed box: every vertex touches 2 quad neighbors
        // within its face group and nothing is boundary; each face has 4 neighbors.
        let ncounts = evaluate_on_domain(&set, "mesh", AttributeDomain::Point, &FieldExpr::NeighborCount, 0).unwrap();
        assert!(ncounts.iter().all(|v| *v == 3.0), "point neighbor counts: {ncounts:?}");
        let pboundary = evaluate_on_domain(&set, "mesh", AttributeDomain::Point, &FieldExpr::IsBoundary, 0).unwrap();
        assert!(pboundary.iter().all(|v| *v == 0.0), "closed box has no boundary verts");
        let fcounts = evaluate_on_domain(&set, "mesh", AttributeDomain::Face, &FieldExpr::NeighborCount, 0).unwrap();
        assert!(fcounts.iter().all(|v| *v == 4.0), "cube face neighbor counts: {fcounts:?}");
    }

    #[test]
    fn curve_radius_tilt_and_length_attributes() {
        let mut set = GeometrySet::new();
        set.curves = vec![
            vec![Vec3::new(0.0, 0.0, 0.0), Vec3::new(1.0, 0.0, 0.0)],
            vec![Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 2.0, 0.0)],
        ];
        set_curve_radius(&mut set, &FieldExpr::Const { value: 0.25 }).unwrap();
        let radius = set.curve_attributes.get("radius").unwrap();
        assert_eq!(radius.storage.len(), 4);
        set_curve_tilt(&mut set, &FieldExpr::PosX).unwrap();
        assert_eq!(set.curve_attributes.get("tilt").unwrap().storage.len(), 4);
        assert_eq!(curve_spline_lengths(&set), vec![1.0, 2.0]);
        store_curve_lengths(&mut set).unwrap();
        assert_eq!(
            set.curve_attributes.get("length").unwrap().storage,
            AttributeStorage::Float(vec![1.0, 2.0])
        );
    }

    #[test]
    fn topology_fields_and_sample_evaluate_index_cross_geometry() {
        let set = box_set();
        let mesh = set.mesh.as_ref().unwrap();
        let corner = AttributeDomain::FaceCorner;

        // FaceOfCorner / IndexInFace in the corner domain (parity G31).
        let fof = evaluate_on_domain(&set, "mesh", corner, &FieldExpr::FaceOfCorner { corner_index: None }, 0).unwrap();
        let expected_fof: Vec<f64> = (0..6).flat_map(|fi| std::iter::repeat(fi as f64).take(4)).collect();
        assert_eq!(fof, expected_fof, "face of corner sequence");
        let iif = evaluate_on_domain(&set, "mesh", corner, &FieldExpr::IndexInFace { corner_index: None }, 0).unwrap();
        assert_eq!(iif, vec![0.0, 1.0, 2.0, 3.0].repeat(6), "index in face sequence");
        let voc = evaluate_on_domain(&set, "mesh", corner, &FieldExpr::VertexOfCorner { corner_index: None }, 0).unwrap();
        let expected_voc: Vec<f64> = mesh.faces.iter().flat_map(|f| f.verts.iter().map(|&v| v as f64)).collect();
        assert_eq!(voc, expected_voc, "vertex of corner sequence");

        // OffsetCornerInFace wraps around the face (negative and large offsets).
        let off_neg = evaluate_on_domain(
            &set,
            "mesh",
            corner,
            &FieldExpr::OffsetCornerInFace {
                corner_index: Some(Box::new(FieldExpr::Const { value: 0.0 })),
                offset: Some(Box::new(FieldExpr::Const { value: -1.0 })),
            },
            0,
        )
        .unwrap();
        assert!(off_neg.iter().all(|&v| v == 3.0), "corner 0 offset -1 wraps to 3: {off_neg:?}");
        let off_fwd = evaluate_on_domain(
            &set,
            "mesh",
            corner,
            &FieldExpr::OffsetCornerInFace {
                corner_index: Some(Box::new(FieldExpr::Const { value: 5.0 })),
                offset: Some(Box::new(FieldExpr::Const { value: 1.0 })),
            },
            0,
        )
        .unwrap();
        assert!(off_fwd.iter().all(|&v| v == 6.0), "corner 5 (face1 idx1) offset +1 is 6: {off_fwd:?}");

        // CornersOfFace: sort index wrapping, weighted sort, totals, invalid -> 0.
        let cof_last = evaluate_on_domain(
            &set,
            "mesh",
            corner,
            &FieldExpr::CornersOfFace {
                face_index: Some(Box::new(FieldExpr::Const { value: 0.0 })),
                sort_index: Some(Box::new(FieldExpr::Const { value: -1.0 })),
                sort_weight: None,
            },
            0,
        )
        .unwrap();
        assert!(cof_last.iter().all(|&v| v == 3.0), "face0 sort -1 is last corner 3: {cof_last:?}");
        let cof_wrap = evaluate_on_domain(
            &set,
            "mesh",
            corner,
            &FieldExpr::CornersOfFace {
                face_index: Some(Box::new(FieldExpr::Const { value: 0.0 })),
                sort_index: Some(Box::new(FieldExpr::Const { value: 5.0 })),
                sort_weight: None,
            },
            0,
        )
        .unwrap();
        assert!(cof_wrap.iter().all(|&v| v == 1.0), "face0 sort 5 wraps to 1: {cof_wrap:?}");
        let cof_weighted = evaluate_on_domain(
            &set,
            "mesh",
            corner,
            &FieldExpr::CornersOfFace {
                face_index: Some(Box::new(FieldExpr::Const { value: 0.0 })),
                sort_index: Some(Box::new(FieldExpr::Const { value: 0.0 })),
                sort_weight: Some(Box::new(FieldExpr::Sub {
                    a: Box::new(FieldExpr::Const { value: 100.0 }),
                    b: Box::new(FieldExpr::Index),
                })),
            },
            0,
        )
        .unwrap();
        assert!(cof_weighted.iter().all(|&v| v == 3.0), "descending weights pick corner 3 first: {cof_weighted:?}");
        let cof_total = evaluate_on_domain(
            &set,
            "mesh",
            corner,
            &FieldExpr::CornersOfFaceTotal { face_index: Some(Box::new(FieldExpr::Const { value: 0.0 })) },
            0,
        )
        .unwrap();
        assert!(cof_total.iter().all(|&v| v == 4.0), "quad faces have 4 corners: {cof_total:?}");
        let cof_invalid = evaluate_on_domain(
            &set,
            "mesh",
            corner,
            &FieldExpr::CornersOfFace {
                face_index: Some(Box::new(FieldExpr::Const { value: 99.0 })),
                sort_index: None,
                sort_weight: None,
            },
            0,
        )
        .unwrap();
        assert!(cof_invalid.iter().all(|&v| v == 0.0), "invalid face yields 0: {cof_invalid:?}");

        // Point/edge totals on the closed box.
        let cov_total = evaluate_on_domain(&set, "mesh", AttributeDomain::Point, &FieldExpr::CornersOfVertexTotal { vertex_index: None }, 0).unwrap();
        assert!(cov_total.iter().all(|&v| v == 3.0), "box vertex touches 3 corners: {cov_total:?}");
        let eov_total = evaluate_on_domain(&set, "mesh", AttributeDomain::Point, &FieldExpr::EdgesOfVertexTotal { vertex_index: None }, 0).unwrap();
        assert!(eov_total.iter().all(|&v| v == 3.0), "box vertex touches 3 edges: {eov_total:?}");
        let coe_total = evaluate_on_domain(&set, "mesh", AttributeDomain::Edge, &FieldExpr::CornersOfEdgeTotal { edge_index: None }, 0).unwrap();
        assert_eq!(coe_total.len(), 12);
        assert!(coe_total.iter().all(|&v| v == 2.0), "closed box edge has 2 corners: {coe_total:?}");

        // Next/previous edge of corner 0 map to the face0 boundary edges.
        let edges = crate::core::attributes::mesh_edge_list(mesh);
        let f0 = &mesh.faces[0].verts;
        let edge_of = |a: usize, b: usize| {
            let key = if a < b { (a, b) } else { (b, a) };
            edges.iter().position(|e| *e == key).unwrap() as f64
        };
        let next0 = evaluate_on_domain(
            &set,
            "mesh",
            corner,
            &FieldExpr::NextEdgeOfCorner { corner_index: Some(Box::new(FieldExpr::Const { value: 0.0 })) },
            0,
        )
        .unwrap();
        assert!(next0.iter().all(|&v| v == edge_of(f0[0], f0[1])), "next edge of corner0: {next0:?}");
        let prev0 = evaluate_on_domain(
            &set,
            "mesh",
            corner,
            &FieldExpr::PrevEdgeOfCorner { corner_index: Some(Box::new(FieldExpr::Const { value: 0.0 })) },
            0,
        )
        .unwrap();
        assert!(prev0.iter().all(|&v| v == edge_of(f0[3], f0[0])), "prev edge of corner0: {prev0:?}");

        // Cross-geometry Sample Index: source line mesh with verts at x=10,20.
        let mut src_mesh = PolyMesh::new();
        src_mesh.verts = vec![Vec3::new(10.0, 0.0, 0.0), Vec3::new(20.0, 0.0, 0.0)];
        let src = GeometrySet::with_mesh(src_mesh);
        let sampled = sample_index(
            &set,
            &src,
            AttributeDomain::Point,
            &FieldExpr::Mod {
                a: Box::new(FieldExpr::Index),
                b: Box::new(FieldExpr::Const { value: 2.0 }),
            },
            &FieldExpr::PosX,
            false,
        )
        .unwrap();
        assert_eq!(sampled, vec![10.0, 20.0, 10.0, 20.0, 10.0, 20.0, 10.0, 20.0]);

        // Out-of-range index: default 0 without clamp, clamped otherwise.
        let oob = sample_index(
            &set,
            &src,
            AttributeDomain::Point,
            &FieldExpr::Const { value: 99.0 },
            &FieldExpr::PosX,
            false,
        )
        .unwrap();
        assert!(oob.iter().all(|&v| v == 0.0), "unclamped out-of-range is 0: {oob:?}");
        let clamped = sample_index(
            &set,
            &src,
            AttributeDomain::Point,
            &FieldExpr::Const { value: 99.0 },
            &FieldExpr::PosX,
            true,
        )
        .unwrap();
        assert!(clamped.iter().all(|&v| v == 20.0), "clamped out-of-range takes last: {clamped:?}");

        // Same-mesh Evaluate at Index reverses PosX.
        let reversed = evaluate_at_index(
            &set,
            AttributeDomain::Point,
            &FieldExpr::Sub {
                a: Box::new(FieldExpr::Const { value: 7.0 }),
                b: Box::new(FieldExpr::Index),
            },
            &FieldExpr::PosX,
            false,
        )
        .unwrap();
        let expected_rev: Vec<f64> = mesh.verts.iter().rev().map(|v| v.x).collect();
        assert_eq!(reversed, expected_rev);

        // Face-domain gather and empty-source error.
        let face_vals = evaluate_at_index(
            &set,
            AttributeDomain::Face,
            &FieldExpr::Const { value: 0.0 },
            &FieldExpr::FaceArea,
            false,
        )
        .unwrap();
        assert_eq!(face_vals, vec![4.0; 6]);
        let empty_src = GeometrySet::with_mesh(PolyMesh::new());
        assert!(sample_index(
            &set,
            &empty_src,
            AttributeDomain::Point,
            &FieldExpr::Const { value: 0.0 },
            &FieldExpr::PosX,
            false,
        )
        .is_err());
    }

    #[test]
    fn vector_color_rotation_domain_evaluation() {
        let set = box_set();
        let mesh = set.mesh.as_ref().unwrap();

        // Vector domain evaluation: Position reproduces the vertices.
        let positions = evaluate_vector_on_domain(
            &set,
            "mesh",
            AttributeDomain::Point,
            &super::VectorFieldExpr::Position,
            0,
        )
        .unwrap();
        assert_eq!(positions, mesh.verts);
        let normals = evaluate_vector_on_domain(
            &set,
            "mesh",
            AttributeDomain::Point,
            &super::VectorFieldExpr::Normal,
            0,
        )
        .unwrap();
        assert!(normals.iter().all(|n| (n.len() - 1.0).abs() < 1e-6), "unit normals: {normals:?}");

        // Color from vector in the corner domain: alpha is 1 everywhere.
        let colors = evaluate_color_on_domain(
            &set,
            "mesh",
            AttributeDomain::FaceCorner,
            &super::ColorFieldExpr::FromVector {
                inner: Box::new(super::VectorFieldExpr::Position),
            },
            0,
        )
        .unwrap();
        assert_eq!(colors.len(), 24);
        assert!(colors.iter().all(|c| c[3] == 1.0), "from-vector alpha: {colors:?}");

        // Rotation domain evaluation: Z by 90 degrees.
        let half_pi = std::f64::consts::FRAC_PI_2;
        let rotations = evaluate_rotation_on_domain(
            &set,
            "mesh",
            AttributeDomain::Point,
            &super::RotationFieldExpr::EulerToRotation {
                euler: Box::new(super::VectorFieldExpr::CombineXYZ {
                    x: Box::new(FieldExpr::Const { value: 0.0 }),
                    y: Box::new(FieldExpr::Const { value: 0.0 }),
                    z: Box::new(FieldExpr::Const { value: half_pi }),
                }),
            },
            0,
        )
        .unwrap();
        let s = (half_pi / 2.0).sin();
        let c = (half_pi / 2.0).cos();
        assert!(
            rotations.iter().all(|q| (q[0] - c).abs() < 1e-9 && q[1].abs() < 1e-9 && q[2].abs() < 1e-9 && (q[3] - s).abs() < 1e-9),
            "z90 quaternions: {rotations:?}"
        );
    }

    #[test]
    fn curve_topology_fields_endpoint_spline_type_and_handles() {
        let mut set = GeometrySet::new();
        set.curves = vec![
            vec![
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(3.0, 0.0, 0.0),
                Vec3::new(3.0, 4.0, 0.0),
            ],
            vec![Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 2.0, 0.0)],
        ];
        let pt = AttributeDomain::Point;
        fn ev(set: &GeometrySet, domain: AttributeDomain, field: &FieldExpr) -> Vec<f64> {
            evaluate_on_domain(set, "curve", domain, field, 0).unwrap()
        }

        // CurveOfPoint / IndexInCurve / SplineIndex / PointIndexInSpline.
        assert_eq!(ev(&set, pt, &FieldExpr::CurveOfPoint { point_index: None }), vec![0.0, 0.0, 0.0, 1.0, 1.0]);
        assert_eq!(ev(&set, pt, &FieldExpr::IndexInCurve { point_index: None }), vec![0.0, 1.0, 2.0, 0.0, 1.0]);
        assert_eq!(ev(&set, pt, &FieldExpr::SplineIndex), vec![0.0, 0.0, 0.0, 1.0, 1.0]);
        assert_eq!(ev(&set, pt, &FieldExpr::PointIndexInSpline), vec![0.0, 1.0, 2.0, 0.0, 1.0]);
        // Explicit point index input.
        assert_eq!(
            ev(
                &set,
                pt,
                &FieldExpr::CurveOfPoint {
                    point_index: Some(Box::new(FieldExpr::Const { value: 4.0 })),
                },
            ),
            vec![1.0; 5]
        );

        // PointsOfCurve with wrapping sort index + totals.
        let poc_last = ev(
            &set,
            pt,
            &FieldExpr::PointsOfCurve {
                curve_index: Some(Box::new(FieldExpr::Const { value: 0.0 })),
                sort_index: Some(Box::new(FieldExpr::Const { value: -1.0 })),
                sort_weight: None,
            },
        );
        assert!(poc_last.iter().all(|&v| v == 2.0), "curve0 sort -1 is global point 2: {poc_last:?}");
        let poc_c1 = ev(
            &set,
            pt,
            &FieldExpr::PointsOfCurve {
                curve_index: Some(Box::new(FieldExpr::Const { value: 1.0 })),
                sort_index: Some(Box::new(FieldExpr::Const { value: 0.0 })),
                sort_weight: None,
            },
        );
        assert!(poc_c1.iter().all(|&v| v == 3.0), "curve1 sort 0 is global point 3: {poc_c1:?}");
        assert_eq!(
            ev(&set, pt, &FieldExpr::PointsOfCurveTotal { curve_index: Some(Box::new(FieldExpr::Const { value: 0.0 })) }),
            vec![3.0; 5]
        );
        assert_eq!(
            ev(&set, pt, &FieldExpr::PointsOfCurveTotal { curve_index: Some(Box::new(FieldExpr::Const { value: 99.0 })) }),
            vec![0.0; 5]
        );

        // Spline Parameter factor/length by arc length (spline-local).
        let params = ev(&set, pt, &FieldExpr::SplineParameter);
        let expected_params = [0.0, 3.0 / 7.0, 1.0, 0.0, 1.0];
        assert!(
            params.iter().zip(expected_params).all(|(a, b)| (a - b).abs() < 1e-12),
            "spline parameters: {params:?}"
        );
        assert_eq!(ev(&set, pt, &FieldExpr::SplineLength), vec![0.0, 3.0, 7.0, 0.0, 2.0]);
        let curve_params = ev(&set, AttributeDomain::Curve, &FieldExpr::SplineParameter);
        assert!((curve_params[0]).abs() < 1e-12 && (curve_params[1] - 7.0 / 9.0).abs() < 1e-12, "curve-domain params: {curve_params:?}");
        assert_eq!(ev(&set, AttributeDomain::Curve, &FieldExpr::SplineLength), vec![0.0, 7.0]);

        // Endpoints + EndpointSelection field and set-level helper.
        assert_eq!(ev(&set, pt, &FieldExpr::IsEndpoint), vec![1.0, 0.0, 1.0, 1.0, 1.0]);
        let endpoints = FieldExpr::EndpointSelection {
            start_size: Box::new(FieldExpr::Const { value: 1.0 }),
            end_size: Box::new(FieldExpr::Const { value: 1.0 }),
        };
        assert_eq!(ev(&set, pt, &endpoints), vec![1.0, 0.0, 1.0, 1.0, 1.0]);
        assert_eq!(curve_endpoint_selection(&set, 2, 0), vec![1.0, 1.0, 0.0, 1.0, 1.0]);
        assert_eq!(curve_endpoint_selection(&set, 0, 0), vec![0.0; 5]);

        // Spline types via attribute (default Poly=0).
        assert_eq!(ev(&set, pt, &FieldExpr::SplineType), vec![0.0; 5]);
        assert_eq!(curve_spline_types(&set), vec![0, 0]);
        assert!(set_curve_spline_types(&mut set, &[1]).is_err());
        set_curve_spline_types(&mut set, &[1, 0]).unwrap();
        assert_eq!(curve_spline_types(&set), vec![1, 0]);
        assert_eq!(ev(&set, pt, &FieldExpr::SplineType), vec![1.0, 1.0, 1.0, 0.0, 0.0]);
        assert_eq!(ev(&set, AttributeDomain::Curve, &FieldExpr::SplineType), vec![1.0, 0.0]);

        // Handle type selection: only Bezier splines match; mode left/both.
        set.set_curve_attribute(NamedAttribute::new(
            "handle_type_left",
            AttributeDomain::Point,
            AttributeStorage::Int(vec![1, 0, 2, 1, 1]),
        ))
        .unwrap();
        let auto_left = FieldExpr::HandleTypeSelection {
            handle_type: "auto".into(),
            mode: "left".into(),
        };
        assert_eq!(ev(&set, pt, &auto_left), vec![1.0, 0.0, 0.0, 0.0, 0.0]);
        let free_both = FieldExpr::HandleTypeSelection {
            handle_type: "free".into(),
            mode: "both".into(),
        };
        assert_eq!(ev(&set, pt, &free_both), vec![1.0, 1.0, 1.0, 0.0, 0.0]);
    }

    #[test]
    fn delete_faces_and_distribute_points() {
        let mut set = box_set();
        let total_faces = set.mesh.as_ref().unwrap().faces.len();
        // Select faces with centroid x > 0.5 via PosX > 0.5 field: PosX-0.5 > 0.5 => x>1 false everywhere on this box (max centroid x =1). Use step: (PosX) > .5 through Mod? Simpler: const 1 deletes all.
        delete_geometry_faces(&mut set, &FieldExpr::Const { value: 1.0 }, false).unwrap();
        assert!(set.mesh.as_ref().unwrap().faces.is_empty());
        assert!(set.mesh_attributes.is_empty(), "mesh attributes dropped after topology change");

        let mesh = make_box(2.0, 2.0, 2.0, 1);
        let cloud = distribute_points_on_faces_to_pointcloud(&mesh, 16, 5, None);
        assert_eq!(cloud.len(), 16);
        let _ = total_faces;
    }
}
