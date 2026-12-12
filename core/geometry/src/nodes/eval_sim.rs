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

/// Pure-geometry XPBD distance-constraint cloth/softbody solver node (§1C/G40).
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
    let g = Vec3::new(gravity[0], gravity[1], gravity[2]);
    let mut edge_set = BTreeSet::new();
    for f in &out.faces {
        let k = f.verts.len();
        for i in 0..k {
            let a = f.verts[i];
            let b = f.verts[(i + 1) % k];
            if a != b {
                edge_set.insert((a.min(b), a.max(b)));
            }
        }
    }
    let compliance = ((1.0 - stiffness.clamp(0.0, 1.0)) * 0.01) / (*dt * *dt);
    // (a, b, rest_length, compliance) — distance constraints.
    let mut constraints: Vec<(usize, usize, f64, f64)> = edge_set
        .into_iter()
        .map(|(a, b)| (a, b, (out.verts[b] - out.verts[a]).len(), compliance))
        .collect();
    // K-SIM16 bend (rod_bend_twist analogue): face-diagonal distance
    // constraints, active only when bend_stiffness > 0 (legacy default off).
    if *bend_stiffness > 0.0 {
        let bend_comp = ((1.0 - bend_stiffness.clamp(0.0, 1.0)) * 0.01) / (*dt * *dt);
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
    let total_steps = (*steps).min(512);
    for _ in 0..total_steps {
        let prev = out.verts.clone();
        for i in 0..out.verts.len() {
            if inv_mass[i] == 0.0 {
                continue;
            }
            vel[i] = (vel[i] + g * *dt) * damp;
            out.verts[i] += vel[i] * *dt;
        }
        // Gauss-Seidel XPBD distance projection passes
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
                // K-SIM16 friction: damp tangential velocity on the floor.
                if *friction > 0.0 {
                    if let Some(fz) = floor_z {
                        if out.verts[i].z <= *fz + 1e-9 {
                            let keep = 1.0 - friction.clamp(0.0, 1.0);
                            vel[i].x *= keep;
                            vel[i].y *= keep;
                        }
                    }
                }
            } else {
                vel[i] = Vec3::ZERO;
            }
        }
    }
    Ok(GeoValue::Mesh(out))
}
