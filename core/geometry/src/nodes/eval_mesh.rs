
use super::graph::GeometryNodeGraph;
use super::*;
use super::rotation_field::quat_to_euler_xyz;
use super::graph::transform_mesh;
use crate::core::boolean::{boolean_op, BoolOp};
use crate::core::deform::solidify_mesh;
use crate::core::ops::subsurf_catmull_clark_creased;
use crate::core::sweep::make_tapered_curve_sweep;
use crate::core::Material;

use crate::core::attributes::{AttributeDomain, AttributeStorage, GeometryAttributes, NamedAttribute};
use crate::core::math::Vec3;
use crate::core::PolyMesh;
use smallvec::smallvec;
use std::collections::{BTreeMap, BTreeSet};


pub(super) fn eval_external_mesh(
    _graph: &GeometryNodeGraph,
    _node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    _visiting: &mut BTreeSet<String>,
    _cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::ExternalMesh { input_key } = kind else { unreachable!() };
    Ok(    {
                let m = external.get(input_key).ok_or_else(|| {
                    format!("[CHECK] missing external mesh '{input_key}' for GeometryNodeGraph")
                })?;
                GeoValue::Mesh(m.clone())
            })
}

pub(super) fn eval_transform(
    graph: &GeometryNodeGraph,
    _node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::Transform { input,
                translate,
                rotate_deg,
                scale, } = kind else { unreachable!() };
    Ok(    {
                let val = graph.eval_node(input, external, visiting, cache)?;
                let mesh = GeometryNodeGraph::coerce_to_mesh(val)?;
                GeoValue::Mesh(transform_mesh(
                    &mesh,
                    Vec3::new(translate[0], translate[1], translate[2]),
                    *rotate_deg,
                    Vec3::new(scale[0], scale[1], scale[2]),
                ))
            })
}

pub(super) fn eval_subdivide(
    graph: &GeometryNodeGraph,
    _node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::Subdivide { input,
                levels,
                crease_sharp, } = kind else { unreachable!() };
    Ok(    {
                let mesh = GeometryNodeGraph::coerce_to_mesh(graph.eval_node(input, external, visiting, cache)?)?;
                GeoValue::Mesh(subsurf_catmull_clark_creased(
                    &mesh,
                    (*levels).into(),
                    (*crease_sharp).then_some(35.0),
                    1,
                ))
            })
}

pub(super) fn eval_subdivide_mesh(
    graph: &GeometryNodeGraph,
    _node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::SubdivideMesh { input, level } = kind else { unreachable!() };
    let mesh = GeometryNodeGraph::coerce_to_mesh(graph.eval_node(input, external, visiting, cache)?)?;
    Ok(GeoValue::Mesh(crate::core::ops::subdivide_mesh_linear(
        &mesh,
        (*level).into(),
        1,
    )))
}

pub(super) fn eval_solidify(
    graph: &GeometryNodeGraph,
    _node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::Solidify { input,
                thickness,
                open_top, } = kind else { unreachable!() };
    Ok(    {
                let mesh = GeometryNodeGraph::coerce_to_mesh(graph.eval_node(input, external, visiting, cache)?)?;
                GeoValue::Mesh(solidify_mesh(&mesh, *thickness, 0.0, *open_top, 1)?)
            })
}

pub(super) fn eval_mesh_bevel(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::MeshBevel { input, width, segments, profile } = kind else { unreachable!() };
    let mesh = GeometryNodeGraph::coerce_to_mesh(graph.eval_node(input, external, visiting, cache)?)?;
    let (out, _) = crate::core::ops::bevel_edges_ex(
        &mesh,
        &crate::selector::EdgeSelector::All,
        crate::core::ops::BevelOptions {
            width: *width,
            segments: *segments,
            super_r: *profile,
            ..Default::default()
        },
        1,
    )
    .map_err(|e| format!("[CHECK] MeshBevel '{node_id}': {e}"))?;
    Ok(GeoValue::Mesh(out))
}

pub(super) fn eval_edge_split(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::EdgeSplit { input, split_angle_deg } = kind else { unreachable!() };
    let mesh = GeometryNodeGraph::coerce_to_mesh(graph.eval_node(input, external, visiting, cache)?)?;
    let mut stack = crate::modifiers::ModifierStack::new();
    stack.push(
        "edge_split",
        crate::modifiers::ModifierKind::EdgeSplit { split_angle_deg: *split_angle_deg },
    );
    let out = stack
        .evaluate(&mesh, 1)
        .map_err(|e| format!("[CHECK] EdgeSplit '{node_id}': {e}"))?;
    Ok(GeoValue::Mesh(out))
}

pub(super) fn eval_dual_mesh(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::DualMesh { input } = kind else { unreachable!() };
    let mesh = GeometryNodeGraph::coerce_to_mesh(graph.eval_node(input, external, visiting, cache)?)?;
    let out = crate::core::ops::dual_mesh(&mesh, 1)
        .map_err(|e| format!("[CHECK] DualMesh '{node_id}': {e}"))?;
    Ok(GeoValue::Mesh(out))
}

pub(super) fn eval_separate_components(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::SeparateComponents { input } = kind else { unreachable!() };
    let mesh = GeometryNodeGraph::coerce_to_mesh(graph.eval_node(input, external, visiting, cache)?)?;
    let mut edge_faces: BTreeMap<(usize, usize), Vec<usize>> = BTreeMap::new();
    for (fi, f) in mesh.faces.iter().enumerate() {
        for k in 0..f.verts.len() {
            let a = f.verts[k];
            let b = f.verts[(k + 1) % f.verts.len()];
            let key = if a < b { (a, b) } else { (b, a) };
            edge_faces.entry(key).or_default().push(fi);
        }
    }
    let mut visited = vec![false; mesh.faces.len()];
    let mut instances: Vec<GeoInstance> = Vec::new();
    for start in 0..mesh.faces.len() {
        if visited[start] {
            continue;
        }
        let mut comp: Vec<usize> = Vec::new();
        let mut stack = vec![start];
        visited[start] = true;
        while let Some(fi) = stack.pop() {
            comp.push(fi);
            let f = &mesh.faces[fi];
            for k in 0..f.verts.len() {
                let a = f.verts[k];
                let b = f.verts[(k + 1) % f.verts.len()];
                let key = if a < b { (a, b) } else { (b, a) };
                if let Some(neigh) = edge_faces.get(&key) {
                    for &nf in neigh {
                        if !visited[nf] {
                            visited[nf] = true;
                            stack.push(nf);
                        }
                    }
                }
            }
        }
        comp.sort_unstable();
        let mut used: Vec<usize> = Vec::new();
        for &fi in &comp {
            for &vi in &mesh.faces[fi].verts {
                if !used.contains(&vi) {
                    used.push(vi);
                }
            }
        }
        used.sort_unstable();
        let remap: BTreeMap<usize, usize> = used.iter().enumerate().map(|(i, &v)| (v, i)).collect();
        let mut sub = PolyMesh::new();
        sub.materials = mesh.materials.clone();
        sub.smooth_angle_deg = mesh.smooth_angle_deg;
        sub.weighted_normals = mesh.weighted_normals;
        for &vi in &used {
            sub.add_vert(mesh.verts[vi]);
        }
        for &fi in &comp {
            let mut f = mesh.faces[fi].clone();
            f.verts = f.verts.iter().map(|&vi| remap[&vi]).collect();
            sub.faces.push(f);
        }
        instances.push(GeoInstance {
            mesh: sub,
            pos: Vec3::ZERO,
            normal: Vec3::Z,
            yaw_rad: 0.0,
            rot_deg: [0.0; 3],
            scale: Vec3::new(1.0, 1.0, 1.0),
        });
    }
    let _ = node_id;
    Ok(GeoValue::Instances(instances))
}

pub(super) fn eval_uv_unwrap(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::UvUnwrap { input, angle_deg, margin } = kind else { unreachable!() };
    let mut mesh = GeometryNodeGraph::coerce_to_mesh(graph.eval_node(input, external, visiting, cache)?)?;
    crate::core::surface::uv::unwrap_lscm(&mut mesh, *angle_deg, *margin)
        .map_err(|e| format!("[CHECK] UvUnwrap '{node_id}': {e}"))?;
    Ok(GeoValue::Mesh(mesh))
}

pub(super) fn eval_uv_pack_islands(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::UvPackIslands { input, margin } = kind else { unreachable!() };
    let mut mesh = GeometryNodeGraph::coerce_to_mesh(graph.eval_node(input, external, visiting, cache)?)?;
    let has_uvs = !mesh.faces.is_empty()
        && mesh.faces.iter().all(|f| !f.uvs.is_empty() && f.uvs.len() == f.verts.len());
    if has_uvs {
        crate::core::surface::uv::uv_arrange_islands(&mut mesh, (*margin as f64).max(0.0))
            .map_err(|e| format!("[CHECK] UvPackIslands '{node_id}': {e}"))?;
    } else {
        crate::core::surface::uv::lightmap_pack(&mut mesh, 66.0, *margin, 0)
            .map_err(|e| format!("[CHECK] UvPackIslands '{node_id}': {e}"))?;
    }
    Ok(GeoValue::Mesh(mesh))
}

pub(super) fn eval_edge_paths_to_curves(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::EdgePathsToCurves { mesh: mesh_id, start_field, next_field } = kind else { unreachable!() };
    let mesh = GeometryNodeGraph::coerce_to_mesh(graph.eval_node(mesh_id, external, visiting, cache)?)?;
    let nv = mesh.verts.len();
    let topo = std::sync::Arc::new(super::topology::MeshTopology::from_mesh(&mesh));
    let normals = super::topology::vertex_normals(&mesh);
    let ctx_of = |i: usize| FieldContext {
        index: i,
        count: nv,
        pos: mesh.verts[i],
        normal: normals.get(i).copied().unwrap_or(Vec3::Z),
        topology: Some(topo.clone()),
        scene_time_s: super::field::scene_time_scope(),
        ..Default::default()
    };
    let is_start = |i: usize| match start_field {
        Some(f) => f.eval(&ctx_of(i)) > 0.5,
        None => true,
    };
    let next_of = |i: usize| -> i64 {
        match next_field {
            Some(f) => f.eval(&ctx_of(i)) as i64,
            None => -1,
        }
    };
    let mut curves: Vec<GeoValue> = Vec::new();
    for start in 0..nv {
        if !is_start(start) {
            continue;
        }
        let second = next_of(start);
        if second < 0 || second as usize >= nv || second as usize == start {
            continue;
        }
        let mut pts: Vec<Vec3> = Vec::new();
        let mut visited = BTreeSet::new();
        let mut cur = start;
        loop {
            if !visited.insert(cur) {
                break;
            }
            pts.push(mesh.verts[cur]);
            let nxt = next_of(cur);
            if nxt < 0 || nxt as usize >= nv {
                break;
            }
            cur = nxt as usize;
        }
        if pts.len() >= 2 {
            curves.push(GeoValue::Curve(pts));
        }
    }
    let _ = node_id;
    match curves.len() {
        1 => Ok(curves.remove(0)),
        _ => Ok(GeoValue::List(curves)),
    }
}

pub(super) fn eval_curve_to_mesh(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::CurveToMesh { curve,
                radius,
                tip_scale,
                radial_segs,
                profile_curve,
                taper_curve, } = kind else { unreachable!() };
    Ok(    {
                let curve_val = graph.eval_node(curve, external, visiting, cache)?;
                let profile: Vec<(f64, f64)> = if let Some(prof_id) = profile_curve {
                    let mut ppts = GeometryNodeGraph::curve_points_of(
                        graph.eval_node(prof_id, external, visiting, cache)?,
                    )
                    .map_err(|_| {
                        format!("[CHECK] CurveToMesh '{node_id}' expected Curve profile_curve")
                    })?;
                    if ppts.len() >= 2 && (ppts[0] - ppts[ppts.len() - 1]).len() < 1e-6 {
                        ppts.pop();
                    }
                    if ppts.len() < 3 {
                        return Err(
                            "[CHECK] CurveToMesh profile_curve requires >= 3 distinct points".into(),
                        );
                    }
                    let y_span = ppts.iter().map(|p| p.y).fold(f64::NEG_INFINITY, f64::max)
                        - ppts.iter().map(|p| p.y).fold(f64::INFINITY, f64::min);
                    if y_span > 1e-6 {
                        ppts.iter().map(|p| (p.x, p.y)).collect()
                    } else {
                        ppts.iter().map(|p| (p.x, p.z)).collect()
                    }
                } else {
                    let segs = (*radial_segs).clamp(4, 32);
                    let r = radius.max(1e-4);
                    (0..segs)
                        .map(|i| {
                            let a = std::f64::consts::TAU * (i as f64) / (segs as f64);
                            (r * a.cos(), r * a.sin())
                        })
                        .collect()
                };
                let scales: Vec<(f64, f64)> = if let Some(tap_id) = taper_curve {
                    let tpts = GeometryNodeGraph::curve_points_of(
                        graph.eval_node(tap_id, external, visiting, cache)?,
                    )
                    .map_err(|_| {
                        format!("[CHECK] CurveToMesh '{node_id}' expected Curve taper_curve")
                    })?;
                    if tpts.len() < 2 {
                        return Err("[CHECK] CurveToMesh taper_curve requires >= 2 points".into());
                    }
                    let y_span = tpts.iter().map(|p| p.y).fold(f64::NEG_INFINITY, f64::max)
                        - tpts.iter().map(|p| p.y).fold(f64::INFINITY, f64::min);
                    let last = (tpts.len() - 1) as f64;
                    tpts.iter()
                        .enumerate()
                        .map(|(i, p)| {
                            let u = i as f64 / last;
                            let s = if y_span > 1e-6 { p.y } else { p.z };
                            (u, s.clamp(0.02, 20.0))
                        })
                        .collect()
                } else {
                    vec![(0.0, 1.0), (1.0, tip_scale.max(0.01))]
                };
                let eval_taper = |u: f64| -> f64 {
                    if scales.len() == 1 {
                        return scales[0].1;
                    }
                    let u = u.clamp(0.0, 1.0);
                    for w in scales.windows(2) {
                        if u <= w[1].0 + 1e-9 {
                            let span = (w[1].0 - w[0].0).max(1e-9);
                            let f = ((u - w[0].0) / span).clamp(0.0, 1.0);
                            return w[0].1 * (1.0 - f) + w[1].1 * f;
                        }
                    }
                    scales.last().map(|s| s.1).unwrap_or(1.0)
                };
                let sample_spline_float = |vals: &[f64], s: usize, e: usize, n_out: usize| -> Vec<f64> {
                    let slice = &vals[s.min(vals.len())..e.min(vals.len())];
                    if slice.is_empty() {
                        return Vec::new();
                    }
                    if slice.len() == n_out {
                        return slice.to_vec();
                    }
                    let last_in = (slice.len() - 1).max(1) as f64;
                    let last_out = (n_out - 1).max(1) as f64;
                    (0..n_out)
                        .map(|i| {
                            let pos = (i as f64 / last_out) * last_in;
                            let i0 = (pos.floor() as usize).min(slice.len() - 1);
                            let i1 = (i0 + 1).min(slice.len() - 1);
                            let frac = pos - i0 as f64;
                            slice[i0] * (1.0 - frac) + slice[i1] * frac
                        })
                        .collect()
                };
                match curve_val {
                    GeoValue::AttributedCurve {
                        points,
                        handles_left,
                        handles_right,
                        spline_type,
                        attributes,
                    } => {
                        let ranges = super::curve::split_spline_ranges(points.len(), &attributes);
                        let splines = super::curve::sample_attributed_curve_splines(
                            &points,
                            &handles_left,
                            &handles_right,
                            spline_type,
                            &attributes,
                        );
                        if splines.is_empty() {
                            return Err("[CHECK] CurveToMesh requires >= 2 control points".into());
                        }
                        let pt_radii = match attributes.get("radius").map(|a| &a.storage) {
                            Some(AttributeStorage::Float(v)) if !v.is_empty() => Some(v.as_slice()),
                            _ => None,
                        };
                        let pt_tilts = match attributes.get("tilt").map(|a| &a.storage) {
                            Some(AttributeStorage::Float(v)) if !v.is_empty() => Some(v.as_slice()),
                            _ => None,
                        };
                        let cyclic_flags = match attributes.get("cyclic").map(|a| &a.storage) {
                            Some(AttributeStorage::Bool(v)) => Some(v.as_slice()),
                            _ => None,
                        };
                        let mut combined = PolyMesh::new();
                        for (si, (pts, (rs, re))) in splines.into_iter().zip(ranges).enumerate() {
                            if pts.len() < 2 {
                                continue;
                            }
                            let cyc = cyclic_flags
                                .and_then(|v| v.get(si).or_else(|| v.first()).copied())
                                .unwrap_or(false);
                            let r_samples = pt_radii.map(|v| sample_spline_float(v, rs, re, pts.len()));
                            let t_samples: Vec<f64> = pt_tilts
                                .map(|v| {
                                    sample_spline_float(v, rs, re, pts.len())
                                        .into_iter()
                                        .map(|rad| rad.to_degrees())
                                        .collect()
                                })
                                .unwrap_or_default();
                            let sp_scales: Vec<(f64, f64)> = if let Some(ref rsamp) = r_samples {
                                let last = (pts.len() - 1).max(1) as f64;
                                (0..pts.len())
                                    .map(|i| {
                                        let u = i as f64 / last;
                                        (u, (eval_taper(u) * rsamp[i]).clamp(1e-4, 1e3))
                                    })
                                    .collect()
                            } else {
                                scales.clone()
                            };
                            let part = crate::core::sweep::make_variable_profile_sweep_tilts(
                                &sp_scales
                                    .iter()
                                    .map(|&(u, sc)| {
                                        (u, profile.iter().map(|&(px, py)| (px * sc, py * sc)).collect())
                                    })
                                    .collect::<Vec<_>>(),
                                &pts,
                                0.0,
                                &t_samples,
                                cyc,
                                (si as u32) + 1,
                            )?;
                            if si == 0 && ranges_len_one(combined.faces.len()) {
                                combined = part;
                            } else {
                                super::graph::append_mesh(&mut combined, &part, (si as u32) + 1);
                            }
                        }
                        if combined.faces.is_empty() {
                            return Err("[CHECK] CurveToMesh requires >= 2 control points".into());
                        }
                        GeoValue::Mesh(combined)
                    }
                    other => {
                        let pts = GeometryNodeGraph::curve_points_of(other)
                            .map_err(|_| format!("[CHECK] CurveToMesh '{node_id}' expected Curve input"))?;
                        if pts.len() < 2 {
                            return Err("[CHECK] CurveToMesh requires >= 2 control points".into());
                        }
                        GeoValue::Mesh(make_tapered_curve_sweep(
                            &profile, &pts, &scales, 0.0, false, 1,
                        )?)
                    }
                }
            })
}

#[inline]
fn ranges_len_one(n: usize) -> bool {
    n == 0
}

pub(super) fn eval_boolean(
    graph: &GeometryNodeGraph,
    _node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::Boolean { a, b, op } = kind else { unreachable!() };
    Ok(    {
                let ma = GeometryNodeGraph::coerce_to_mesh(graph.eval_node(a, external, visiting, cache)?)?;
                let mb = GeometryNodeGraph::coerce_to_mesh(graph.eval_node(b, external, visiting, cache)?)?;
                let kind = match op.trim().to_ascii_lowercase().as_str() {
                    "difference" | "diff" | "sub" => BoolOp::Difference,
                    "intersect" => BoolOp::Intersect,
                    "union" => BoolOp::Union,
                    other => {
                        return Err(format!(
                            "[CHECK] boolean node: unknown op '{other}' (expected difference/intersect/union)"
                        ))
                    }
                };
                GeoValue::Mesh(boolean_op(&ma, &mb, kind, Some(b), 1)?)
            })
}

pub(super) fn eval_realize_instances(
    graph: &GeometryNodeGraph,
    _node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::RealizeInstances { instances } = kind else { unreachable!() };
    Ok(    {
                let v = graph.eval_node(instances, external, visiting, cache)?;
                GeoValue::Mesh(GeometryNodeGraph::coerce_to_mesh(v)?)
            })
}

pub(super) fn eval_join_geometry(
    graph: &GeometryNodeGraph,
    _node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::JoinGeometry { inputs } = kind else { unreachable!() };
    if inputs.is_empty() {
        return Ok(GeoValue::Mesh(PolyMesh::new()));
    }
    let mut vals: Vec<GeoValue> = Vec::with_capacity(inputs.len());
    for inp in inputs {
        vals.push(graph.eval_node(inp, external, visiting, cache)?);
    }

    if vals.iter().all(|v| matches!(v, GeoValue::Points(_))) {
        let mut all_pts = Vec::new();
        for v in vals {
            if let GeoValue::Points(pts) = v {
                all_pts.extend(pts);
            }
        }
        return Ok(GeoValue::Points(all_pts));
    }
    if vals.iter().all(|v| matches!(v, GeoValue::Instances(_))) {
        let mut all_insts = Vec::new();
        for v in vals {
            if let GeoValue::Instances(insts) = v {
                all_insts.extend(insts);
            }
        }
        return Ok(GeoValue::Instances(all_insts));
    }
    if vals
        .iter()
        .all(|v| matches!(v, GeoValue::Curve(_) | GeoValue::AttributedCurve { .. }))
    {
        let mut points = Vec::new();
        let mut handles_left = Vec::new();
        let mut handles_right = Vec::new();
        let mut spline_offsets: Vec<i64> = Vec::new();
        let mut cyclic_flags: Vec<bool> = Vec::new();
        let mut spline_type = CurveSplineType::Poly;
        let mut merged_attrs = GeometryAttributes::new();
        let mut point_attrs_all_match = true;
        let mut common_point_attrs: Option<Vec<String>> = None;

        for (vi, v) in vals.iter().enumerate() {
            match v {
                GeoValue::Curve(pts) => {
                    spline_offsets.push(points.len() as i64);
                    cyclic_flags.push(false);
                    points.extend_from_slice(pts);
                    handles_left.extend_from_slice(pts);
                    handles_right.extend_from_slice(pts);
                    if !pts.is_empty() {
                        point_attrs_all_match = false;
                    }
                }
                GeoValue::AttributedCurve {
                    points: pts,
                    handles_left: hl,
                    handles_right: hr,
                    spline_type: st,
                    attributes,
                } => {
                    if vi == 0 {
                        spline_type = *st;
                    }
                    let base = points.len();
                    if let Some(AttributeStorage::Int(offs)) =
                        attributes.get("spline_offsets").map(|a| &a.storage)
                    {
                        let cyc = match attributes.get("cyclic").map(|a| &a.storage) {
                            Some(AttributeStorage::Bool(b)) => Some(b),
                            _ => None,
                        };
                        for (si, &off) in offs.iter().enumerate() {
                            spline_offsets.push(base as i64 + off.max(0));
                            let is_c = cyc
                                .and_then(|b| b.get(si).copied().or_else(|| b.first().copied()))
                                .unwrap_or(false);
                            cyclic_flags.push(is_c);
                        }
                    } else {
                        spline_offsets.push(base as i64);
                        let is_c = match attributes.get("cyclic").map(|a| &a.storage) {
                            Some(AttributeStorage::Bool(b)) => b.first().copied().unwrap_or(false),
                            _ => false,
                        };
                        cyclic_flags.push(is_c);
                    }
                    points.extend_from_slice(pts);
                    if hl.len() == pts.len() {
                        handles_left.extend_from_slice(hl);
                    } else {
                        handles_left.extend_from_slice(pts);
                    }
                    if hr.len() == pts.len() {
                        handles_right.extend_from_slice(hr);
                    } else {
                        handles_right.extend_from_slice(pts);
                    }
                    let mut pkeys: Vec<String> = attributes
                        .iter()
                        .filter(|(_, a)| a.domain == AttributeDomain::Point)
                        .map(|(k, _)| k.clone())
                        .collect();
                    pkeys.sort();
                    if let Some(prev) = &common_point_attrs {
                        if prev != &pkeys {
                            point_attrs_all_match = false;
                        }
                    } else {
                        common_point_attrs = Some(pkeys);
                    }
                }
                _ => {}
            }
        }
        if point_attrs_all_match {
            if let Some(pkeys) = common_point_attrs {
                for key in pkeys {
                    let mut acc: Option<AttributeStorage> = None;
                    for v in &vals {
                        if let GeoValue::AttributedCurve { attributes, .. } = v {
                            if let Some(a) = attributes.get(&key) {
                                match &mut acc {
                                    None => acc = Some(a.storage.clone()),
                                    Some(dst) => {
                                        let _ = dst.append_from(&a.storage);
                                    }
                                }
                            }
                        }
                    }
                    if let Some(storage) = acc {
                        merged_attrs.attributes.insert(
                            key.clone(),
                            NamedAttribute::new(key, AttributeDomain::Point, storage),
                        );
                    }
                }
            }
        }
        merged_attrs.attributes.insert(
            "spline_offsets".into(),
            NamedAttribute::new("spline_offsets", AttributeDomain::Curve, AttributeStorage::Int(spline_offsets)),
        );
        merged_attrs.attributes.insert(
            "cyclic".into(),
            NamedAttribute::new("cyclic", AttributeDomain::Curve, AttributeStorage::Bool(cyclic_flags)),
        );
        return Ok(GeoValue::AttributedCurve {
            points,
            handles_left,
            handles_right,
            spline_type,
            attributes: merged_attrs,
        });
    }

    let mut combined = PolyMesh::new();
    for v in vals {
        let m = GeometryNodeGraph::coerce_to_mesh(v)?;
        combined.append_mesh(&m);
    }
    if combined.named_attributes.is_empty() {
        Ok(GeoValue::Mesh(combined))
    } else {
        let attributes = combined.named_attributes.clone();
        Ok(GeoValue::Attributed {
            mesh: combined,
            attributes,
        })
    }
}

pub(super) fn eval_set_material_color(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::SetMaterialColor { input,
                rgba,
                metallic,
                roughness, } = kind else { unreachable!() };
    Ok(    {
                let mut m = GeometryNodeGraph::coerce_to_mesh(graph.eval_node(input, external, visiting, cache)?)?;
                let mat = Material {
                    name: format!("node_{node_id}"),
                    color: *rgba,
                    metallic: metallic.clamp(0.0, 1.0),
                    roughness: roughness.clamp(0.04, 1.0),
                    ..Default::default()
                };
                if m.materials.is_empty() {
                    m.materials.push(mat);
                } else {
                    for slot in &mut m.materials {
                        *slot = mat.clone();
                    }
                }
                GeoValue::Mesh(m)
            })
}


fn cdt_signed_area_2d(pts: &[[f64; 2]]) -> f64 {
    let n = pts.len();
    if n < 3 {
        return 0.0;
    }
    let mut s = 0.0;
    for i in 0..n {
        let j = (i + 1) % n;
        s += pts[i][0] * pts[j][1] - pts[j][0] * pts[i][1];
    }
    0.5 * s
}

fn cdt_point_in_poly_2d(p: [f64; 2], poly: &[[f64; 2]]) -> bool {
    let mut inside = false;
    let n = poly.len();
    let mut j = n.saturating_sub(1);
    for i in 0..n {
        let (xi, yi) = (poly[i][0], poly[i][1]);
        let (xj, yj) = (poly[j][0], poly[j][1]);
        if ((yi > p[1]) != (yj > p[1]))
            && (p[0] < (xj - xi) * (p[1] - yi) / (yj - yi + 1e-30) + xi)
        {
            inside = !inside;
        }
        j = i;
    }
    inside
}

fn cdt_cross2(a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> f64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

fn cdt_seg_proper_intersect(
    a: [f64; 2],
    b: [f64; 2],
    c: [f64; 2],
    d: [f64; 2],
) -> Option<(f64, f64, [f64; 2])> {
    let (dx1, dy1) = (b[0] - a[0], b[1] - a[1]);
    let (dx2, dy2) = (d[0] - c[0], d[1] - c[1]);
    let denom = dx1 * dy2 - dy1 * dx2;
    if denom.abs() < 1e-12 {
        return None;
    }
    let (rx, ry) = (c[0] - a[0], c[1] - a[1]);
    let t = (rx * dy2 - ry * dx2) / denom;
    let u = (rx * dy1 - ry * dx1) / denom;
    if t > 1e-9 && t < 1.0 - 1e-9 && u > 1e-9 && u < 1.0 - 1e-9 {
        Some((t, u, [a[0] + t * dx1, a[1] + t * dy1]))
    } else {
        None
    }
}

fn cdt_point_in_tri(p: [f64; 2], a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> bool {
    let c1 = cdt_cross2(a, b, p);
    let c2 = cdt_cross2(b, c, p);
    let c3 = cdt_cross2(c, a, p);
    c1 >= -1e-10 && c2 >= -1e-10 && c3 >= -1e-10
}

fn cdt_bridge_hole(
    outer: Vec<(usize, [f64; 2])>,
    hole: Vec<(usize, [f64; 2])>,
) -> Vec<(usize, [f64; 2])> {
    if hole.is_empty() || outer.is_empty() {
        return outer;
    }
    let Some((m_hi, &(_, m_pt))) = hole
        .iter()
        .enumerate()
        .max_by(|(_, (_, a)), (_, (_, b))| a[0].total_cmp(&b[0]).then_with(|| a[1].total_cmp(&b[1])))
    else {
        return outer;
    };

    let n = outer.len();
    let mut best_x = f64::INFINITY;
    let mut best_edge = 0usize;
    let mut best_ix = [m_pt[0] + 1.0, m_pt[1]];
    for i in 0..n {
        let p0 = outer[i].1;
        let p1 = outer[(i + 1) % n].1;
        if (p0[1] <= m_pt[1] && p1[1] >= m_pt[1]) || (p1[1] <= m_pt[1] && p0[1] >= m_pt[1]) {
            let dy = p1[1] - p0[1];
            if dy.abs() < 1e-14 {
                continue;
            }
            let x_int = p0[0] + (m_pt[1] - p0[1]) * (p1[0] - p0[0]) / dy;
            if x_int >= m_pt[0] - 1e-12 && x_int < best_x {
                best_x = x_int;
                best_edge = i;
                best_ix = [x_int, m_pt[1]];
            }
        }
    }
    let e0 = best_edge;
    let e1 = (best_edge + 1) % n;
    let mut v_idx = if outer[e0].1[0] >= outer[e1].1[0] { e0 } else { e1 };
    let v_cand = outer[v_idx].1;
    if (best_ix[0] - v_cand[0]).hypot(best_ix[1] - v_cand[1]) > 1e-12 {
        let tri_ccw = cdt_cross2(m_pt, best_ix, v_cand) >= 0.0;
        let (ta, tb, tc) = if tri_ccw {
            (m_pt, best_ix, v_cand)
        } else {
            (m_pt, v_cand, best_ix)
        };
        let mut best_ang = (v_cand[1] - m_pt[1]).abs().atan2((v_cand[0] - m_pt[0]).max(1e-12));
        let mut best_dist = (v_cand[0] - m_pt[0]).hypot(v_cand[1] - m_pt[1]);
        for (idx, &(_, q)) in outer.iter().enumerate() {
            if idx == v_idx || q[0] < m_pt[0] - 1e-12 {
                continue;
            }
            if (q[0] - m_pt[0]).abs() < 1e-12 && (q[1] - m_pt[1]).abs() < 1e-12 {
                continue;
            }
            if cdt_point_in_tri(q, ta, tb, tc) {
                let ang = (q[1] - m_pt[1]).abs().atan2((q[0] - m_pt[0]).max(1e-12));
                let d = (q[0] - m_pt[0]).hypot(q[1] - m_pt[1]);
                if ang < best_ang - 1e-12 || ((ang - best_ang).abs() <= 1e-12 && d < best_dist) {
                    best_ang = ang;
                    best_dist = d;
                    v_idx = idx;
                }
            }
        }
    }

    let mut out = Vec::with_capacity(outer.len() + hole.len() + 2);
    for (i, item) in outer.iter().enumerate() {
        out.push(*item);
        if i == v_idx {
            for k in 0..hole.len() {
                out.push(hole[(m_hi + k) % hole.len()]);
            }
            out.push(hole[m_hi]);
            out.push(*item);
        }
    }
    out
}

fn cdt_ear_clip(ring: &[(usize, [f64; 2])]) -> Vec<[usize; 3]> {
    if ring.len() < 3 {
        return Vec::new();
    }
    let mut work: Vec<(usize, [f64; 2])> = ring.to_vec();
    let mut tris = Vec::with_capacity(work.len().saturating_sub(2));
    let mut guard = 0usize;
    let limit = work.len() * work.len() + 8;
    while work.len() > 3 && guard < limit {
        guard += 1;
        let m = work.len();
        let mut clipped = false;
        for i in 0..m {
            let prev = (i + m - 1) % m;
            let next = (i + 1) % m;
            let (ia, pa) = work[prev];
            let (ib, pb) = work[i];
            let (ic, pc) = work[next];
            if ia == ib || ib == ic || ic == ia {
                work.remove(i);
                clipped = true;
                break;
            }
            if cdt_cross2(pa, pb, pc) <= 1e-12 {
                continue;
            }
            let any_inside = (0..m).any(|k| {
                if k == prev || k == i || k == next {
                    return false;
                }
                let (ik, pk) = work[k];
                if ik == ia || ik == ib || ik == ic {
                    return false;
                }
                cdt_point_in_tri(pk, pa, pb, pc)
            });
            if !any_inside {
                tris.push([ia, ib, ic]);
                work.remove(i);
                clipped = true;
                break;
            }
        }
        if !clipped {
            break;
        }
    }
    if work.len() == 3 && work[0].0 != work[1].0 && work[1].0 != work[2].0 && work[2].0 != work[0].0 {
        if cdt_cross2(work[0].1, work[1].1, work[2].1).abs() > 1e-12 {
            tris.push([work[0].0, work[1].0, work[2].0]);
        }
    }
    tris
}

#[path = "eval_mesh_ops.rs"]
mod eval_mesh_ops;
pub(crate) use self::eval_mesh_ops::*;

