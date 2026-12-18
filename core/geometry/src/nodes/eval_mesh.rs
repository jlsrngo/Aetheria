//! Geometry node evaluation: eval_mesh nodes (`geometry::nodes::eval_mesh`, parity G38 split).
//! Extracted arm bodies from `GeometryNodeGraph::eval_node`; dispatch stays in `graph.rs`.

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
    // Loose-parts split (Blender Separate Components): flood-fill faces
    // over shared edges; one identity-transform instance per component.
    // Vertices not referenced by any face are dropped.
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
        // Compact sub-mesh over the component's referenced vertices.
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
    // Blender walk: from each start vertex follow next pointers,
    // stopping at invalid/self-revisiting vertices; the visited set
    // resets per curve so overlapping paths are allowed.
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
                    // Audit B9: unknown op strings must error instead of
                    // silently evaluating as Union.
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

    // F38: Preserve homogeneous Points, Instances, and Curve domains (+ attributes/offsets);
    // otherwise merge meshes via `PolyMesh::append_mesh` preserving ALL domains/layers/loose_edges.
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

// ---- Audit F37: 2D CDT helpers (holes, self-intersections, Delaunay flips) ----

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

/// Eberly visible-vertex bridge merging hole (CW) into outer (CCW) ring.
fn cdt_bridge_hole(
    outer: Vec<(usize, [f64; 2])>,
    hole: Vec<(usize, [f64; 2])>,
) -> Vec<(usize, [f64; 2])> {
    if hole.is_empty() || outer.is_empty() {
        return outer;
    }
    // Find rightmost vertex M on hole.
    let (m_hi, &(_, m_pt)) = hole
        .iter()
        .enumerate()
        .max_by(|(_, (_, a)), (_, (_, b))| a[0].total_cmp(&b[0]).then_with(|| a[1].total_cmp(&b[1])))
        .unwrap();

    // Intersect horizontal +X ray from M against all outer edges [p0, p1]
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
    // If the +X ray hit an existing vertex directly (`best_ix == v_cand`), it is
    // strictly visible along the ray and forms a degenerate line — no reflex search needed.
    if (best_ix[0] - v_cand[0]).hypot(best_ix[1] - v_cand[1]) > 1e-12 {
        // Check if any vertex of outer falls inside non-degenerate triangle (M, best_ix, v_cand),
        // picking minimum angle from +X (tie-broken by nearest distance, per Eberly).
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
                        // Check quad (opp_i, u, opp_j, v) is strictly convex and violates Delaunay circle.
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

/// Splits intersecting 2D closed loops into disjoint simple even-odd bounded regions.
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

    // Deduplicate all subsegment vertices & build planar graph to trace simple cycles.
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
                // Next turn clockwise in CCW-sorted star traces bounded CCW region.
                let next = nbrs[(pos + nbrs.len() - 1) % nbrs.len()].0;
                used.insert((cur, next));
                prev = cur;
                cur = next;
            }
            if closed && cyc.len() >= 4 {
                cyc.pop();
                let poly: Vec<[f64; 2]> = cyc.into_iter().map(|i| pts[i]).collect();
                if cdt_signed_area_2d(&poly) > 1e-10 {
                    // Pick an interior point via triangle ear / centroid check and apply even-odd parity.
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

pub(super) fn eval_fill_curve(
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

    // Determine projection basis: keep exact XY if planar in Z, else Newell plane basis.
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

    // Audit F37: split self-intersections / cross-intersections before nesting & CDT bridging.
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

    // Nesting parity classification: depth even = outer contour, depth odd = inner hole.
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
            // Holes must wind CW for Eberly bridging.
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
        // Sort holes by max X descending so successive bridges never cross prior holes.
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

pub(super) fn eval_set_material(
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

pub(super) fn eval_set_shade_smooth(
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

pub(super) fn eval_extrude_mesh(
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
                // Boundary edges: exactly one adjacent face.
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

pub(super) fn eval_extrude_mesh_mode(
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

    // Default: "faces" mode (supports `individual` per-face vs connected region extrusion).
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
        // Boundary of selected region (edges touched by exactly one selected face).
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

pub(super) fn eval_mesh_to_curve(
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
                // Boundary edges (single adjacent face) walked into the longest loop.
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
                let start = *adjacency.keys().next().unwrap();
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

pub(super) fn eval_geometry_to_instance(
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

pub(super) fn eval_separate_vector(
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

pub(super) fn eval_combine_vector(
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

pub(super) fn eval_separate_color(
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

pub(super) fn eval_combine_color(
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

pub(super) fn eval_separate_rotation(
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

pub(super) fn eval_combine_rotation(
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

pub(super) fn eval_separate_scale(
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

pub(super) fn eval_combine_scale(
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
