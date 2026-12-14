//! Geometry node evaluation: Simulation Zone, Bake, and External Import nodes (§1C parity).
//! Extracted arm bodies from `GeometryNodeGraph::eval_node`; dispatch stays in `graph.rs`.

use super::graph::GeometryNodeGraph;
use super::*;
use crate::core::attributes::{AttributeDomain, AttributeStorage, GeometryAttributes, NamedAttribute};
use crate::core::math::Vec3;
use crate::core::PolyMesh;
use smallvec::SmallVec;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

fn fnv1a_bytes(mut h: u64, bytes: &[u8]) -> u64 {
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

pub(super) fn eval_simulation_zone(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::SimulationZone {
        initial,
        step_nodes,
        state_param,
        step_output,
        steps,
        dt,
        skip_frames,
    } = kind
    else {
        unreachable!()
    };
    if !dt.is_finite() || *dt < 0.0 {
        return Err(format!(
            "[CHECK] SimulationZone '{node_id}': dt must be finite and >= 0 (got {dt})"
        ));
    }
    let mut state = graph.eval_node(initial, external, visiting, cache)?;
    let total_steps = (*steps).min(1024);
    if total_steps == 0 || step_nodes.is_empty() {
        return Ok(state);
    }
    let step_graph = GeometryNodeGraph {
        nodes: step_nodes.clone(),
        output_node: step_output.clone(),
    };
    // K-SIM16 Skip: body runs every (skip+1)th frame with scaled sim_dt.
    let stride = skip_frames.saturating_add(1).max(1);
    let mut frame = 0usize;
    while frame < total_steps {
        let chunk = stride.min(total_steps - frame);
        let mut step_cache = BTreeMap::new();
        step_cache.insert(state_param.clone(), state);
        step_cache.insert("sim_dt".to_string(), GeoValue::Float(*dt * chunk as f64));
        step_cache.insert("sim_frame".to_string(), GeoValue::Float(frame as f64));
        let mut step_visiting = BTreeSet::new();
        state = step_graph.eval_node(step_output, external, &mut step_visiting, &mut step_cache)?;
        frame += chunk;
    }
    Ok(state)
}

/// K-SIM16 Repeat Zone: stateless iteration (Blender Repeat Zone subset).
pub(super) fn eval_repeat_zone(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::RepeatZone {
        initial,
        body_nodes,
        state_param,
        body_output,
        iterations,
    } = kind
    else {
        unreachable!()
    };
    let mut state = graph.eval_node(initial, external, visiting, cache)?;
    let total = (*iterations).min(1024);
    if total == 0 || body_nodes.is_empty() {
        return Ok(state);
    }
    let body_graph = GeometryNodeGraph {
        nodes: body_nodes.clone(),
        output_node: body_output.clone(),
    };
    for idx in 0..total {
        let mut body_cache = BTreeMap::new();
        body_cache.insert(state_param.clone(), state);
        body_cache.insert("repeat_index".to_string(), GeoValue::Float(idx as f64));
        let mut body_visiting = BTreeSet::new();
        state = body_graph.eval_node(body_output, external, &mut body_visiting, &mut body_cache)?;
        let _ = node_id;
    }
    Ok(state)
}

/// K-SIM16 For Each Geometry Element: per-element body evaluation,
/// outputs joined into one mesh (point/face domains).
pub(super) fn eval_for_each_element(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::ForEachElement {
        input,
        domain,
        body_nodes,
        body_output,
    } = kind
    else {
        unreachable!()
    };
    if domain != "point" && domain != "face" {
        return Err(format!(
            "[CHECK] ForEachElement '{node_id}': domain must be \"point\" or \"face\" (got '{domain}')"
        ));
    }
    let mesh = GeometryNodeGraph::coerce_to_mesh(graph.eval_node(input, external, visiting, cache)?)?;
    let body_graph = GeometryNodeGraph {
        nodes: body_nodes.clone(),
        output_node: body_output.clone(),
    };
    let mut joined = PolyMesh::new();
    let mut append = |joined: &mut PolyMesh, src: &PolyMesh| {
        let voff = joined.verts.len();
        joined.verts.extend_from_slice(&src.verts);
        if joined.materials.is_empty() {
            joined.materials = src.materials.clone();
        }
        for f in &src.faces {
            let verts: SmallVec<[usize; 4]> = f.verts.iter().map(|&v| v + voff).collect();
            let fi = joined.add_face(verts, 0, None);
            joined.faces[fi].uvs = f.uvs.clone();
            joined.faces[fi].mat_id = f.mat_id;
        }
    };
    let run_body = |elem_mesh: PolyMesh, joined: &mut PolyMesh| -> Result<(), String> {
        let mut ext = external.clone();
        ext.insert("input".to_string(), elem_mesh);
        let mut visiting2 = BTreeSet::new();
        let mut cache2 = BTreeMap::new();
        let val = body_graph.eval_node(body_output, &ext, &mut visiting2, &mut cache2)?;
        let out_mesh = GeometryNodeGraph::coerce_to_mesh(val)?;
        append(joined, &out_mesh);
        Ok(())
    };
    if domain == "point" {
        for v in &mesh.verts {
            let mut elem = PolyMesh::new();
            elem.add_vert(*v);
            run_body(elem, &mut joined)?;
        }
    } else {
        for fi in 0..mesh.faces.len() {
            let mut elem = PolyMesh::new();
            elem.materials = mesh.materials.clone();
            let mut idxs = Vec::new();
            for &vi in &mesh.faces[fi].verts {
                idxs.push(elem.add_vert(mesh.verts[vi]));
            }
            elem.add_face(idxs.as_slice(), 0, None);
            run_body(elem, &mut joined)?;
        }
    }
    Ok(GeoValue::Mesh(joined))
}

pub(super) fn eval_bake_geometry(
    graph: &GeometryNodeGraph,
    _node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::BakeGeometry { input, bake_id } = kind else {
        unreachable!()
    };
    let val = graph.eval_node(input, external, visiting, cache)?;
    match val {
        GeoValue::Mesh(mesh) => {
            let mut attrs = GeometryAttributes::new();
            let h = fnv1a_bytes(0xcbf29ce484222325, bake_id.as_bytes())
                ^ crate::core::verify::mesh_deterministic_hash(&mesh);
            let h_f64 = (h & ((1u64 << 53) - 1)) as f64;
            let n = mesh.verts.len();
            if n > 0 {
                attrs.attributes.insert(
                    "bake_hash".to_string(),
                    NamedAttribute::new(
                        "bake_hash",
                        AttributeDomain::Point,
                        AttributeStorage::Float(vec![h_f64; n]),
                    ),
                );
            }
            Ok(GeoValue::Attributed {
                mesh,
                attributes: attrs,
            })
        }
        GeoValue::Attributed {
            mesh,
            mut attributes,
        } => {
            let h = fnv1a_bytes(0xcbf29ce484222325, bake_id.as_bytes())
                ^ crate::core::verify::mesh_deterministic_hash(&mesh);
            let h_f64 = (h & ((1u64 << 53) - 1)) as f64;
            let n = mesh.verts.len();
            if n > 0 {
                attributes.attributes.insert(
                    "bake_hash".to_string(),
                    NamedAttribute::new(
                        "bake_hash",
                        AttributeDomain::Point,
                        AttributeStorage::Float(vec![h_f64; n]),
                    ),
                );
            }
            Ok(GeoValue::Attributed { mesh, attributes })
        }
        other => Ok(other),
    }
}

pub(super) fn eval_import_obj(
    _graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    _external: &BTreeMap<String, PolyMesh>,
    _visiting: &mut BTreeSet<String>,
    _cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::ImportObj { path } = kind else {
        unreachable!()
    };
    let bytes = std::fs::read(Path::new(path))
        .map_err(|e| format!("[CHECK] ImportObj '{node_id}' failed reading '{path}': {e}"))?;
    let mesh = crate::core::io::import::read_obj_bytes(&bytes)
        .map_err(|e| format!("[CHECK] ImportObj '{node_id}': {e}"))?;
    Ok(GeoValue::Mesh(mesh))
}

pub(super) fn eval_import_stl(
    _graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    _external: &BTreeMap<String, PolyMesh>,
    _visiting: &mut BTreeSet<String>,
    _cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::ImportStl { path } = kind else {
        unreachable!()
    };
    let bytes = std::fs::read(Path::new(path))
        .map_err(|e| format!("[CHECK] ImportStl '{node_id}' failed reading '{path}': {e}"))?;
    let mesh = crate::core::io::import::read_stl_bytes(&bytes)
        .map_err(|e| format!("[CHECK] ImportStl '{node_id}': {e}"))?;
    Ok(GeoValue::Mesh(mesh))
}

pub(super) fn eval_import_csv(
    _graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    _external: &BTreeMap<String, PolyMesh>,
    _visiting: &mut BTreeSet<String>,
    _cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::ImportCsv { path } = kind else {
        unreachable!()
    };
    let text = std::fs::read_to_string(Path::new(path))
        .map_err(|e| format!("[CHECK] ImportCsv '{node_id}' failed reading '{path}': {e}"))?;
    let mut points = Vec::new();
    for (line_no, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let cols: Vec<&str> = line.split([',', ';', '\t']).map(str::trim).collect();
        if cols.len() < 2 {
            return Err(format!(
                "[CHECK] ImportCsv '{node_id}': line {} has < 2 columns",
                line_no + 1
            ));
        }
        let Ok(x) = cols[0].parse::<f64>() else {
            if line_no == 0 {
                // Allow a non-numeric CSV header row.
                continue;
            }
            return Err(format!(
                "[CHECK] ImportCsv '{node_id}': non-numeric x on line {}",
                line_no + 1
            ));
        };
        let y = cols[1].parse::<f64>().map_err(|_| {
            format!(
                "[CHECK] ImportCsv '{node_id}': non-numeric y on line {}",
                line_no + 1
            )
        })?;
        let z = if cols.len() >= 3 {
            cols[2].parse::<f64>().map_err(|_| {
                format!(
                    "[CHECK] ImportCsv '{node_id}': non-numeric z on line {}",
                    line_no + 1
                )
            })?
        } else {
            0.0
        };
        if !(x.is_finite() && y.is_finite() && z.is_finite()) {
            return Err(format!(
                "[CHECK] ImportCsv '{node_id}': non-finite coordinate on line {}",
                line_no + 1
            ));
        }
        points.push(PointSample {
            pos: Vec3::new(x, y, z),
            normal: Vec3::Z,
            yaw_rad: 0.0,
        });
    }
    Ok(GeoValue::Points(points))
}

pub(super) fn eval_import_text(
    _graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    _external: &BTreeMap<String, PolyMesh>,
    _visiting: &mut BTreeSet<String>,
    _cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::ImportText { path } = kind else {
        unreachable!()
    };
    let text = std::fs::read_to_string(Path::new(path))
        .map_err(|e| format!("[CHECK] ImportText '{node_id}' failed reading '{path}': {e}"))?;
    let mut bundle = BTreeMap::new();
    bundle.insert(
        "line_count".to_string(),
        GeoValue::Float(text.lines().count() as f64),
    );
    bundle.insert(
        "byte_count".to_string(),
        GeoValue::Float(text.len() as f64),
    );
    Ok(GeoValue::Bundle(bundle))
}

pub(super) fn eval_import_ply(
    _graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    _external: &BTreeMap<String, PolyMesh>,
    _visiting: &mut BTreeSet<String>,
    _cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::ImportPly { path } = kind else {
        unreachable!()
    };
    let text = std::fs::read_to_string(Path::new(path))
        .map_err(|e| format!("[CHECK] ImportPly '{node_id}' failed reading '{path}': {e}"))?;
    let mut lines = text.lines();
    let Some(first) = lines.next() else {
        return Err(format!("[CHECK] ImportPly '{node_id}': empty file"));
    };
    if first.trim() != "ply" {
        return Err(format!("[CHECK] ImportPly '{node_id}': missing 'ply' header"));
    }
    let mut n_verts: usize = 0;
    let mut n_faces: usize = 0;
    let mut ascii = false;
    let mut found_end = false;
    for raw in &mut lines {
        let line = raw.trim();
        if line == "end_header" {
            found_end = true;
            break;
        }
        let mut parts = line.split_whitespace();
        match (parts.next(), parts.next(), parts.next()) {
            (Some("format"), Some("ascii"), _) => ascii = true,
            (Some("format"), Some(other), _) => {
                return Err(format!(
                    "[CHECK] ImportPly '{node_id}': only ASCII PLY supported (got '{other}')"
                ));
            }
            (Some("element"), Some("vertex"), Some(n)) => {
                n_verts = n.parse().map_err(|_| {
                    format!("[CHECK] ImportPly '{node_id}': invalid vertex count '{n}'")
                })?;
            }
            (Some("element"), Some("face"), Some(n)) => {
                n_faces = n.parse().map_err(|_| {
                    format!("[CHECK] ImportPly '{node_id}': invalid face count '{n}'")
                })?;
            }
            _ => {}
        }
    }
    if !found_end || !ascii {
        return Err(format!(
            "[CHECK] ImportPly '{node_id}': expected ASCII PLY header with end_header"
        ));
    }
    let mut mesh = PolyMesh::new();
    for vi in 0..n_verts {
        let row = lines.next().ok_or_else(|| {
            format!("[CHECK] ImportPly '{node_id}': unexpected EOF at vertex {vi}")
        })?;
        let coords: Vec<f64> = row
            .split_whitespace()
            .take(3)
            .map(|s| s.parse::<f64>())
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| format!("[CHECK] ImportPly '{node_id}': invalid vertex row {vi}"))?;
        if coords.len() < 3 || coords.iter().any(|c| !c.is_finite()) {
            return Err(format!(
                "[CHECK] ImportPly '{node_id}': incomplete or non-finite vertex {vi}"
            ));
        }
        mesh.add_vert(Vec3::new(coords[0], coords[1], coords[2]));
    }
    if n_faces == 0 {
        let pts = mesh
            .verts
            .into_iter()
            .map(|pos| PointSample {
                pos,
                normal: Vec3::Z,
                yaw_rad: 0.0,
            })
            .collect();
        return Ok(GeoValue::Points(pts));
    }
    for fi in 0..n_faces {
        let row = lines.next().ok_or_else(|| {
            format!("[CHECK] ImportPly '{node_id}': unexpected EOF at face {fi}")
        })?;
        let mut nums = row.split_whitespace();
        let cnt: usize = nums
            .next()
            .ok_or_else(|| format!("[CHECK] ImportPly '{node_id}': empty face {fi}"))?
            .parse()
            .map_err(|_| format!("[CHECK] ImportPly '{node_id}': invalid face count {fi}"))?;
        let verts: SmallVec<[usize; 4]> = nums
            .take(cnt)
            .map(|s| s.parse::<usize>())
            .collect::<Result<SmallVec<_>, _>>()
            .map_err(|_| format!("[CHECK] ImportPly '{node_id}': invalid face index {fi}"))?;
        if verts.len() != cnt || verts.iter().any(|&v| v >= n_verts) {
            return Err(format!(
                "[CHECK] ImportPly '{node_id}': out-of-range face {fi}"
            ));
        }
        if verts.len() >= 3 {
            mesh.add_face(verts, 1, None);
        }
    }
    Ok(GeoValue::Mesh(mesh))
}

pub(super) fn eval_import_vdb(
    _graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    _external: &BTreeMap<String, PolyMesh>,
    _visiting: &mut BTreeSet<String>,
    _cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::ImportVdb { path } = kind else { unreachable!() };
    let bytes = std::fs::read(Path::new(path))
        .map_err(|e| format!("[CHECK] ImportVdb '{node_id}': cannot read '{path}': {e}"))?;
    Ok(GeoValue::SparseVolume(super::io_formats::parse_vdb_bytes(&bytes)?))
}

pub(super) fn eval_import_spz(
    _graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    _external: &BTreeMap<String, PolyMesh>,
    _visiting: &mut BTreeSet<String>,
    _cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::ImportSpz { path } = kind else { unreachable!() };
    let bytes = std::fs::read(Path::new(path))
        .map_err(|e| format!("[CHECK] ImportSpz '{node_id}': cannot read '{path}': {e}"))?;
    Ok(GeoValue::Points(super::io_formats::parse_spz_bytes(&bytes)?))
}

fn xpbd_closest_pt_on_tri(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> (Vec3, [f64; 3]) {
    let ab = b - a;
    let ac = c - a;
    let ap = p - a;
    let d1 = ab.dot(ap);
    let d2 = ac.dot(ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return (a, [1.0, 0.0, 0.0]);
    }
    let bp = p - b;
    let d3 = ab.dot(bp);
    let d4 = ac.dot(bp);
    if d3 >= 0.0 && d4 <= d3 {
        return (b, [0.0, 1.0, 0.0]);
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return (a + ab * v, [1.0 - v, v, 0.0]);
    }
    let cp = p - c;
    let d5 = ab.dot(cp);
    let d6 = ac.dot(cp);
    if d6 >= 0.0 && d5 <= d6 {
        return (c, [0.0, 0.0, 1.0]);
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return (a + ac * w, [1.0 - w, 0.0, w]);
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return (b + (c - b) * w, [0.0, 1.0 - w, w]);
    }
    let denom = 1.0 / (va + vb + vc);
    let v = vb * denom;
    let w = vc * denom;
    (a + ab * v + ac * w, [1.0 - v - w, v, w])
}

/// Pure-geometry XPBD cloth/softbody solver node (§1C/G40): edge distance
/// constraints, face-diagonal shear constraints, true dihedral-angle bending
/// across interior manifold edges (tris & quads), floor plane + optional
/// obstacle collider mesh with friction.
pub(super) fn eval_xpbd_solver(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::XpbdSolver {
        mesh,
        steps,
        dt,
        gravity,
        stiffness,
        damping,
        pin_top,
        floor_z,
        iterations,
        pinned_indices,
        bend_stiffness,
        friction,
        constraint_coloring,
        collider,
    } = kind
    else {
        unreachable!()
    };
    if !dt.is_finite() || *dt <= 0.0 {
        return Err(format!("[CHECK] XpbdSolver '{node_id}': dt must be finite and > 0"));
    }
    let mut out = GeometryNodeGraph::coerce_to_mesh(
        graph.eval_node(mesh, external, visiting, cache)?,
    )?;
    if out.verts.is_empty() || *steps == 0 {
        return Ok(GeoValue::Mesh(out));
    }
    let mut col_edges: Vec<(Vec3, Vec3)> = Vec::new();
    let col_tris: Vec<(Vec3, Vec3, Vec3, Vec3, Vec3, Vec3, Vec3)> = if let Some(cid) = collider {
        let cm = GeometryNodeGraph::coerce_to_mesh(graph.eval_node(cid, external, visiting, cache)?)?;
        let mut seen_edges = std::collections::BTreeSet::new();
        for f in &cm.faces {
            let m = f.verts.len();
            for k in 0..m {
                let (u, v) = (f.verts[k], f.verts[(k + 1) % m]);
                let ek = if u < v { (u, v) } else { (v, u) };
                if seen_edges.insert(ek) {
                    col_edges.push((cm.verts[ek.0], cm.verts[ek.1]));
                }
            }
        }
        let mut vnorms = vec![Vec3::ZERO; cm.verts.len()];
        for fi in 0..cm.faces.len() {
            let fnrm = cm.face_normal(fi);
            let fa = cm.face_area(fi).max(1e-12);
            for &vi in &cm.faces[fi].verts {
                if vi < vnorms.len() {
                    vnorms[vi] += fnrm * fa;
                }
            }
        }
        for n in &mut vnorms {
            *n = n.normalized();
        }
        let mut tris = Vec::new();
        for fi in 0..cm.faces.len() {
            let f = &cm.faces[fi];
            let m = f.verts.len();
            if m < 3 {
                continue;
            }
            for k in 1..m - 1 {
                let (ia, ib, ic) = (f.verts[0], f.verts[k], f.verts[k + 1]);
                let (a, b, c) = (cm.verts[ia], cm.verts[ib], cm.verts[ic]);
                let fnrm = (b - a).cross(c - a).normalized();
                if fnrm.len_sq() > 1e-24 {
                    tris.push((
                        a,
                        b,
                        c,
                        fnrm,
                        vnorms.get(ia).copied().filter(|n| n.len_sq() > 1e-12).unwrap_or(fnrm),
                        vnorms.get(ib).copied().filter(|n| n.len_sq() > 1e-12).unwrap_or(fnrm),
                        vnorms.get(ic).copied().filter(|n| n.len_sq() > 1e-12).unwrap_or(fnrm),
                    ));
                }
            }
        }
        tris
    } else {
        Vec::new()
    };
    let (col_bmin, col_bmax, col_margin, col_ext) = if col_tris.is_empty() {
        (Vec3::ZERO, Vec3::ZERO, 0.0, 0.0)
    } else {
        let mut mn = Vec3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY);
        let mut mx = Vec3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
        for &(a, b, c, _, _, _, _) in &col_tris {
            mn = mn.min(a).min(b).min(c);
            mx = mx.max(a).max(b).max(c);
        }
        let ext = (mx - mn).len().max(1e-6);
        let pad = 0.02 * ext;
        (mn - Vec3::splat(pad), mx + Vec3::splat(pad), 0.004 * ext, ext)
    };
    let g = Vec3::new(gravity[0], gravity[1], gravity[2]);
    let mut edge_set = BTreeSet::new();
    let mut edge_adj: BTreeMap<(usize, usize), Vec<usize>> = BTreeMap::new();
    for (fi, f) in out.faces.iter().enumerate() {
        let k = f.verts.len();
        for i in 0..k {
            let a = f.verts[i];
            let b = f.verts[(i + 1) % k];
            if a != b {
                let key = (a.min(b), a.max(b));
                edge_set.insert(key);
                edge_adj.entry(key).or_default().push(fi);
            }
        }
    }
    let compliance = ((1.0 - stiffness.clamp(0.0, 1.0)) * 0.01) / (*dt * *dt);
    // (a, b, rest_length, compliance) — distance constraints.
    let mut constraints: Vec<(usize, usize, f64, f64)> = edge_set
        .into_iter()
        .map(|(a, b)| (a, b, (out.verts[b] - out.verts[a]).len(), compliance))
        .collect();
    // K-SIM16 bend: face-diagonal shear constraints on quads + true XPBD
    // dihedral-angle bending across interior manifold edges (tris and quads).
    let mut dihedral_bends: Vec<(usize, usize, usize, usize, f64)> = Vec::new();
    let bend_comp = if *bend_stiffness > 0.0 {
        ((1.0 - bend_stiffness.clamp(0.0, 1.0)) * 0.01) / (*dt * *dt)
    } else {
        0.0
    };
    let avg_e2 = (constraints.iter().map(|c| c.2 * c.2).sum::<f64>()
        / (constraints.len().max(1) as f64))
        .max(1e-6);
    let bend_angle_comp = if *bend_stiffness > 0.0 {
        ((1.0 - bend_stiffness.clamp(0.0, 1.0)).powi(2) * 0.25) / (*dt * *dt * avg_e2)
    } else {
        0.0
    };
    if *bend_stiffness > 0.0 {
        let mut diag_set = BTreeSet::new();
        for f in &out.faces {
            let k = f.verts.len();
            if k >= 4 {
                for i in 0..k {
                    let a = f.verts[i];
                    let b = f.verts[(i + 2) % k];
                    if a != b {
                        diag_set.insert((a.min(b), a.max(b)));
                    }
                }
            }
        }
        for (a, b) in diag_set {
            constraints.push((a, b, (out.verts[b] - out.verts[a]).len(), bend_comp));
        }
        for (&(ea, eb), flist) in &edge_adj {
            if flist.len() != 2 {
                continue;
            }
            let f0 = &out.faces[flist[0]].verts;
            let f1 = &out.faces[flist[1]].verts;
            // Pick oriented edge `(p0, p1)` matching face 0 loop order so normals align cleanly.
            let mut p0 = ea;
            let mut p1 = eb;
            for k in 0..f0.len() {
                if f0[k] == ea && f0[(k + 1) % f0.len()] == eb {
                    p0 = ea;
                    p1 = eb;
                    break;
                } else if f0[k] == eb && f0[(k + 1) % f0.len()] == ea {
                    p0 = eb;
                    p1 = ea;
                    break;
                }
            }
            let opp0 = f0.iter().copied().find(|&v| v != ea && v != eb);
            let opp1 = f1.iter().copied().find(|&v| v != ea && v != eb);
            if let (Some(p2), Some(p3)) = (opp0, opp1) {
                if p2 == p3 {
                    continue;
                }
                let e = out.verts[p1] - out.verts[p0];
                let e_sq = e.len_sq();
                let c1 = e.cross(out.verts[p2] - out.verts[p0]);
                let c2 = (out.verts[p3] - out.verts[p0]).cross(e);
                let l1 = c1.len();
                let l2 = c2.len();
                // Skip sliver/thickness side walls (`aspect < 0.05`) so solid-extruded sheets stay flexible.
                if e_sq > 1e-12 && l1 > 0.05 * e_sq && l2 > 0.05 * e_sq {
                    let d = (c1 / l1).dot(c2 / l2).clamp(-1.0, 1.0);
                    dihedral_bends.push((p0, p1, p2, p3, d.acos()));
                }
            }
        }
    }
    // K-SIM16 constraint coloring: stable-order constraints by color group.
    if *constraint_coloring {
        let colors = super::graph::color_distance_constraints(&out);
        let mut order: Vec<usize> = (0..constraints.len()).collect();
        order.sort_by_key(|&i| {
            let (a, b, _, _) = constraints[i];
            // Distance constraints occupy the first `colors.len()` slots in
            // lexicographic edge order (bend diagonals appended after).
            let key = constraints[..colors.len()]
                .iter()
                .position(|&(x, y, _, _)| x == a && y == b)
                .unwrap_or(usize::MAX);
            colors.get(key).copied().unwrap_or(0)
        });
        constraints = order.into_iter().map(|i| constraints[i]).collect();
    }
    let max_z = out
        .verts
        .iter()
        .map(|v| v.z)
        .fold(f64::NEG_INFINITY, f64::max);
    let mut inv_mass = vec![1.0f64; out.verts.len()];
    if *pin_top {
        for (i, v) in out.verts.iter().enumerate() {
            if (v.z - max_z).abs() < 1e-5 {
                inv_mass[i] = 0.0;
            }
        }
    }
    // K-SIM16 pin_position constraint.
    for &pi in pinned_indices {
        if pi < inv_mass.len() {
            inv_mass[pi] = 0.0;
        }
    }
    let mut vel = vec![Vec3::ZERO; out.verts.len()];
    let damp = (1.0 - *damping).clamp(0.0, 1.0);
    let edge_damp = (*damping).clamp(0.0, 1.0) * 0.25;
    let total_steps = (*steps).min(512);
    let mut contact_normal: Vec<Option<Vec3>> = vec![None; out.verts.len()];
    for _ in 0..total_steps {
        let prev = out.verts.clone();
        for i in 0..out.verts.len() {
            contact_normal[i] = None;
            if inv_mass[i] == 0.0 {
                continue;
            }
            vel[i] = (vel[i] + g * *dt) * damp;
            out.verts[i] += vel[i] * *dt;
        }
        // Gauss-Seidel XPBD distance + dihedral-bend + collision passes
        for _ in 0..(*iterations).clamp(1, 32) {
            for &(a, b, rest, comp_c) in &constraints {
                let wa = inv_mass[a];
                let wb = inv_mass[b];
                let wsum = wa + wb + comp_c;
                if wsum <= 1e-12 {
                    continue;
                }
                let diff = out.verts[b] - out.verts[a];
                let len = diff.len();
                if len <= 1e-12 {
                    continue;
                }
                let err = len - rest;
                let corr = diff * (err / (len * wsum));
                if wa > 0.0 {
                    out.verts[a] = out.verts[a] + corr * wa;
                }
                if wb > 0.0 {
                    out.verts[b] = out.verts[b] - corr * wb;
                }
            }
            // True dihedral-angle XPBD bending (Müller/Bridson): preserves rest_phi on tris & quads.
            for &(p0, p1, p2, p3, rest_phi) in &dihedral_bends {
                let (w0, w1, w2, w3) = (inv_mass[p0], inv_mass[p1], inv_mass[p2], inv_mass[p3]);
                if w0 + w1 + w2 + w3 == 0.0 {
                    continue;
                }
                let (v0, v1, v2, v3) = (out.verts[p0], out.verts[p1], out.verts[p2], out.verts[p3]);
                let e = v1 - v0;
                let r2 = v2 - v0;
                let r3 = v3 - v0;
                let c1 = e.cross(r2);
                let c2 = r3.cross(e);
                let l1 = c1.len();
                let l2 = c2.len();
                if l1 <= 1e-12 || l2 <= 1e-12 {
                    continue;
                }
                let n1 = c1 * (1.0 / l1);
                let n2 = c2 * (1.0 / l2);
                let d = n1.dot(n2).clamp(-1.0, 1.0);
                let s2 = 1.0 - d * d;
                if s2 <= 1e-10 {
                    continue;
                }
                let phi = d.acos();
                let err = phi - rest_phi;
                if err.abs() <= 1e-7 {
                    continue;
                }
                let inv_s = -1.0 / s2.sqrt();
                let u1 = (n2 - n1 * d) * (1.0 / l1);
                let u2 = (n1 - n2 * d) * (1.0 / l2);
                let q2 = u1.cross(e) * inv_s;
                let q3 = e.cross(u2) * inv_s;
                let q1 = (r2.cross(u1) + u2.cross(r3)) * inv_s;
                let q0 = Vec3::ZERO - q1 - q2 - q3;
                let denom = w0 * q0.len_sq()
                    + w1 * q1.len_sq()
                    + w2 * q2.len_sq()
                    + w3 * q3.len_sq()
                    + bend_angle_comp;
                if denom <= 1e-12 {
                    continue;
                }
                let lam = -err / denom;
                if w0 > 0.0 { out.verts[p0] += q0 * (lam * w0); }
                if w1 > 0.0 { out.verts[p1] += q1 * (lam * w1); }
                if w2 > 0.0 { out.verts[p2] += q2 * (lam * w2); }
                if w3 > 0.0 { out.verts[p3] += q3 * (lam * w3); }
            }
            if !col_tris.is_empty() {
                for (i, p) in out.verts.iter_mut().enumerate() {
                    if inv_mass[i] == 0.0 {
                        continue;
                    }
                    if p.x < col_bmin.x
                        || p.x > col_bmax.x
                        || p.y < col_bmin.y
                        || p.y > col_bmax.y
                        || p.z < col_bmin.z
                        || p.z > col_bmax.z
                    {
                        continue;
                    }
                    let mut best: Option<(f64, Vec3, Vec3)> = None;
                    for &(a, b, c, fnrm, na, nb, nc) in &col_tris {
                        let (cp, bary) = xpbd_closest_pt_on_tri(*p, a, b, c);
                        let d2 = (*p - cp).len_sq();
                        if best.as_ref().is_none_or(|(bd, _, _)| d2 < *bd) {
                            let sn = (na * bary[0] + nb * bary[1] + nc * bary[2]).normalized();
                            let n = if sn.len_sq() > 1e-12 { sn } else { fnrm };
                            best = Some((d2, cp, n));
                        }
                    }
                    if let Some((_d2, cp, n)) = best {
                        let sd = (*p - cp).dot(n);
                        if sd < col_margin && sd > -0.25 * col_ext {
                            *p = cp + n * col_margin;
                            contact_normal[i] = Some(n);
                        }
                    }
                }
            }
            if !col_edges.is_empty() {
                for &(a, b, _rest, _comp) in &constraints {
                    let wa = inv_mass[a];
                    let wb = inv_mass[b];
                    let wsum = wa + wb;
                    if wsum <= 1e-12 {
                        continue;
                    }
                    let (pa, pb) = (out.verts[a], out.verts[b]);
                    let emin = pa.min(pb) - Vec3::splat(col_margin);
                    let emax = pa.max(pb) + Vec3::splat(col_margin);
                    if emax.x < col_bmin.x || emin.x > col_bmax.x
                        || emax.y < col_bmin.y || emin.y > col_bmax.y
                        || emax.z < col_bmin.z || emin.z > col_bmax.z
                    {
                        continue;
                    }
                    for &(c0, c1) in &col_edges {
                        let (p_cloth, p_col, s) = xpbd_closest_pts_seg_seg(pa, pb, c0, c1);
                        let diff = p_cloth - p_col;
                        let d2 = diff.len_sq();
                        if d2 > 1e-24 && d2 < col_margin * col_margin {
                            let d = d2.sqrt();
                            let n = diff / d;
                            let push = col_margin - d;
                            let b0 = 1.0 - s;
                            let b1 = s;
                            let denom = wa * b0 * b0 + wb * b1 * b1;
                            if denom > 1e-12 {
                                let k = push / denom;
                                if wa > 0.0 {
                                    out.verts[a] += n * (k * wa * b0);
                                    contact_normal[a].get_or_insert(n);
                                }
                                if wb > 0.0 {
                                    out.verts[b] += n * (k * wb * b1);
                                    contact_normal[b].get_or_insert(n);
                                }
                            }
                        }
                    }
                }
            }
            if let Some(fz) = floor_z {
                for (i, p) in out.verts.iter_mut().enumerate() {
                    if inv_mass[i] > 0.0 && p.z < *fz {
                        p.z = *fz;
                    }
                }
            }
        }
        for i in 0..out.verts.len() {
            if inv_mass[i] > 0.0 {
                vel[i] = (out.verts[i] - prev[i]) / *dt;
                // K-SIM16 Coulomb friction: damp tangential velocity only (preserve normal).
                if *friction > 0.0 {
                    let keep = 1.0 - friction.clamp(0.0, 1.0);
                    if let Some(fz) = floor_z {
                        if out.verts[i].z <= *fz + 1e-9 {
                            vel[i].x *= keep;
                            vel[i].y *= keep;
                        }
                    }
                    if let Some(n) = contact_normal[i] {
                        let vn = n * vel[i].dot(n);
                        let vt = vel[i] - vn;
                        vel[i] = vn + vt * keep;
                    }
                }
            } else {
                vel[i] = Vec3::ZERO;
            }
        }
        // XPBD edge-wise linear damping (`LinearDampingConstraintSet`): damps relative stretch
        // velocity along edges while preserving rigid-body motion.
        if edge_damp > 0.0 {
            for &(a, b, _rest, _comp) in &constraints {
                let wa = inv_mass[a];
                let wb = inv_mass[b];
                let wsum = wa + wb;
                if wsum <= 1e-12 {
                    continue;
                }
                let dir = (out.verts[b] - out.verts[a]).normalized();
                if dir.len_sq() < 1e-12 {
                    continue;
                }
                let dv = (vel[b] - vel[a]).dot(dir) * edge_damp;
                if wa > 0.0 {
                    vel[a] += dir * (dv * (wa / wsum));
                }
                if wb > 0.0 {
                    vel[b] = vel[b] - dir * (dv * (wb / wsum));
                }
            }
        }
    }
    Ok(GeoValue::Mesh(out))
}

fn xpbd_closest_pts_seg_seg(p1: Vec3, q1: Vec3, p2: Vec3, q2: Vec3) -> (Vec3, Vec3, f64) {
    let d1 = q1 - p1;
    let d2 = q2 - p2;
    let r = p1 - p2;
    let a = d1.dot(d1);
    let e = d2.dot(d2);
    let f = d2.dot(r);
    let (s, t) = if a <= 1e-18 && e <= 1e-18 {
        (0.0, 0.0)
    } else if a <= 1e-18 {
        (0.0, (f / e).clamp(0.0, 1.0))
    } else {
        let c = d1.dot(r);
        if e <= 1e-18 {
            ((-c / a).clamp(0.0, 1.0), 0.0)
        } else {
            let b = d1.dot(d2);
            let denom = a * e - b * b;
            let mut s = if denom != 0.0 { ((b * f - c * e) / denom).clamp(0.0, 1.0) } else { 0.0 };
            let mut t = (b * s + f) / e;
            if t < 0.0 {
                t = 0.0;
                s = (-c / a).clamp(0.0, 1.0);
            } else if t > 1.0 {
                t = 1.0;
                s = ((b - c) / a).clamp(0.0, 1.0);
            }
            (s, t)
        }
    };
    (p1 + d1 * s, p2 + d2 * t, s)
}
