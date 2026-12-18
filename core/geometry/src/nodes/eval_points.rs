//! Geometry node evaluation: eval_points nodes (`geometry::nodes::eval_points`, parity G38 split).
//! Extracted arm bodies from `GeometryNodeGraph::eval_node`; dispatch stays in `graph.rs`.

use super::graph::GeometryNodeGraph;
use super::*;
use super::graph::{mesh_bounds, point_in_mesh};
use crate::core::math::Vec3;
use crate::core::PolyMesh;
use std::collections::{BTreeMap, BTreeSet};


pub(super) fn eval_distribute_points_on_faces(
    graph: &GeometryNodeGraph,
    _node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::DistributePointsOnFaces { mesh,
                count,
                seed,
                density_field, } = kind else { unreachable!() };
    Ok(    {
                let m = GeometryNodeGraph::coerce_to_mesh(graph.eval_node(mesh, external, visiting, cache)?)?;
                GeoValue::Points(distribute_points_on_mesh(
                    &m,
                    *count,
                    *seed,
                    density_field.as_ref(),
                ))
            })
}

pub(super) fn eval_instance_on_points(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::InstanceOnPoints { points,
                instance,
                base_scale,
                scale_field,
                align_to_normal,
                seed, } = kind else { unreachable!() };
    Ok(    {
                let GeoValue::Points(pts) = graph.eval_node(points, external, visiting, cache)?
                else {
                    return Err(format!(
                        "[CHECK] InstanceOnPoints '{node_id}' expected Points input"
                    ));
                };
                let inst_mesh =
                    GeometryNodeGraph::coerce_to_mesh(graph.eval_node(instance, external, visiting, cache)?)?;
                let total = pts.len().max(1);
                let out: Vec<GeoInstance> = pts
                    .into_iter()
                    .enumerate()
                    .map(|(i, pt)| {
                        let s_mul = scale_field
                            .as_ref()
                            .map(|fe| {
                                fe.eval(&FieldContext {
                                    index: i,
                                    count: total,
                                    pos: pt.pos,
                                    normal: pt.normal,
                                    seed: *seed,
                                ..Default::default() })
                                .max(0.01)
                            })
                            .unwrap_or(1.0);
                        let sc = (base_scale * s_mul).max(0.01);
                        GeoInstance {
                            mesh: inst_mesh.clone(),
                            pos: pt.pos,
                            normal: if *align_to_normal { pt.normal } else { Vec3::Z },
                            yaw_rad: pt.yaw_rad,
                            rot_deg: [0.0; 3],
                            scale: Vec3::splat(sc),
                        }
                    })
                    .collect();
                GeoValue::Instances(out)
            })
}

pub(super) fn eval_distribute_points_in_grid(
    graph: &GeometryNodeGraph,
    _node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::DistributePointsInGrid { mesh,
                grid_resolution, } = kind else { unreachable!() };
    Ok(    {
                let m = GeometryNodeGraph::coerce_to_mesh(graph.eval_node(mesh, external, visiting, cache)?)?;
                let Some((min, max)) = mesh_bounds(&m) else {
                    return Err("[CHECK] DistributePointsInGrid needs a non-empty mesh".into());
                };
                let [nx, ny, nz] = *grid_resolution;
                let mut samples = Vec::new();
                for iz in 0..nz.max(1) {
                    for iy in 0..ny.max(1) {
                        for ix in 0..nx.max(1) {
                            let p = Vec3::new(
                                min.x + (max.x - min.x) * (ix as f64 + 0.5) / nx.max(1) as f64,
                                min.y + (max.y - min.y) * (iy as f64 + 0.5) / ny.max(1) as f64,
                                min.z + (max.z - min.z) * (iz as f64 + 0.5) / nz.max(1) as f64,
                            );
                            if point_in_mesh(&m, p) {
                                samples.push(PointSample {
                                    pos: p,
                                    normal: Vec3::Z,
                                    yaw_rad: 0.0,
                                });
                            }
                        }
                    }
                }
                GeoValue::Points(samples)
            })
}

pub(super) fn eval_distribute_points_in_volume(
    graph: &GeometryNodeGraph,
    _node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::DistributePointsInVolume { mesh, count, seed } = kind else { unreachable!() };
    Ok(    {
                let m = GeometryNodeGraph::coerce_to_mesh(graph.eval_node(mesh, external, visiting, cache)?)?;
                let Some((min, max)) = mesh_bounds(&m) else {
                    return Err("[CHECK] DistributePointsInVolume needs a non-empty mesh".into());
                };
                let mut samples = Vec::new();
                let max_tries = (*count).saturating_mul(50).max(1);
                for i in 0..max_tries {
                    if samples.len() >= *count {
                        break;
                    }
                    let p = Vec3::new(
                        min.x + (max.x - min.x) * hash_unit_f64(*seed, i, 1),
                        min.y + (max.y - min.y) * hash_unit_f64(*seed, i, 2),
                        min.z + (max.z - min.z) * hash_unit_f64(*seed, i, 3),
                    );
                    if point_in_mesh(&m, p) {
                        samples.push(PointSample {
                            pos: p,
                            normal: Vec3::Z,
                            yaw_rad: 0.0,
                        });
                    }
                }
                GeoValue::Points(samples)
            })
}

pub(super) fn eval_points_to_volume(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::PointsToVolume { points, voxel_size } = kind else { unreachable!() };
    Ok(    {
                let GeoValue::Points(samples) = graph.eval_node(points, external, visiting, cache)? else {
                    return Err(format!("[CHECK] PointsToVolume '{node_id}' expected Points input"));
                };
                if samples.is_empty() {
                    return Err("[CHECK] PointsToVolume needs at least one point".into());
                }
                let voxel = (*voxel_size).clamp(0.01, 10.0);
                let mut min = samples[0].pos;
                let mut max = samples[0].pos;
                for s in &samples {
                    min.x = min.x.min(s.pos.x);
                    min.y = min.y.min(s.pos.y);
                    min.z = min.z.min(s.pos.z);
                    max.x = max.x.max(s.pos.x);
                    max.y = max.y.max(s.pos.y);
                    max.z = max.z.max(s.pos.z);
                }
                let origin = Vec3::new(
                    (min.x / voxel).floor() * voxel,
                    (min.y / voxel).floor() * voxel,
                    (min.z / voxel).floor() * voxel,
                );
                let dims = [
                    (((max.x - origin.x) / voxel).ceil() as usize).clamp(1, 256),
                    (((max.y - origin.y) / voxel).ceil() as usize).clamp(1, 256),
                    (((max.z - origin.z) / voxel).ceil() as usize).clamp(1, 256),
                ];
                let mut density = vec![0.0f32; dims[0] * dims[1] * dims[2]];
                for s in &samples {
                    let ix = (((s.pos.x - origin.x) / voxel).floor() as usize).min(dims[0] - 1);
                    let iy = (((s.pos.y - origin.y) / voxel).floor() as usize).min(dims[1] - 1);
                    let iz = (((s.pos.z - origin.z) / voxel).floor() as usize).min(dims[2] - 1);
                    density[ix + dims[0] * (iy + dims[1] * iz)] += 1.0;
                }
                GeoValue::Volume(
                    crate::core::model::geometry_set::VolumeGrid::new(origin, voxel, dims, density)?,
                )
            })
}
