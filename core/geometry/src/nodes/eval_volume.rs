//! Geometry node evaluation: eval_volume nodes (`geometry::nodes::eval_volume`, parity G38 split).
//! Extracted arm bodies from `GeometryNodeGraph::eval_node`; dispatch stays in `graph.rs`.

use super::graph::GeometryNodeGraph;
use super::*;
use super::graph::{mesh_bounds, point_in_mesh};
use crate::core::math::Vec3;
use crate::core::PolyMesh;
use std::collections::{BTreeMap, BTreeSet};


pub(super) fn eval_mesh_to_volume(
    graph: &GeometryNodeGraph,
    _node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::MeshToVolume { mesh, voxel_size } = kind else { unreachable!() };
    Ok(    {
                let m = GeometryNodeGraph::coerce_to_mesh(graph.eval_node(mesh, external, visiting, cache)?)?;
                let voxel = (*voxel_size).clamp(0.01, 10.0);
                let (min, max) = mesh_bounds(&m)
                    .ok_or("[CHECK] MeshToVolume needs a non-empty mesh")?;
                let dims = [
                    (((max.x - min.x) / voxel).ceil() as usize).clamp(1, 64),
                    (((max.y - min.y) / voxel).ceil() as usize).clamp(1, 64),
                    (((max.z - min.z) / voxel).ceil() as usize).clamp(1, 64),
                ];
                let mut density = Vec::with_capacity(dims[0] * dims[1] * dims[2]);
                for iz in 0..dims[2] {
                    for iy in 0..dims[1] {
                        for ix in 0..dims[0] {
                            let p = Vec3::new(
                                min.x + (ix as f64 + 0.5) * voxel,
                                min.y + (iy as f64 + 0.5) * voxel,
                                min.z + (iz as f64 + 0.5) * voxel,
                            );
                            density.push(if point_in_mesh(&m, p) { 1.0 } else { 0.0 });
                        }
                    }
                }
                GeoValue::Volume(
                    crate::core::model::geometry_set::VolumeGrid::new(min, voxel, dims, density)?,
                )
            })
}

pub(super) fn eval_volume_to_mesh(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::VolumeToMesh { volume, threshold } = kind else { unreachable!() };
    Ok(    {
                let GeoValue::Volume(grid) = graph.eval_node(volume, external, visiting, cache)? else {
                    return Err(format!("[CHECK] VolumeToMesh '{node_id}' expected Volume input"));
                };
                let max_corner = Vec3::new(
                    grid.origin.x + grid.dims[0] as f64 * grid.voxel_size,
                    grid.origin.y + grid.dims[1] as f64 * grid.voxel_size,
                    grid.origin.z + grid.dims[2] as f64 * grid.voxel_size,
                );
                let sample_grid = grid.clone();
                let thr = *threshold;
                GeoValue::Mesh(crate::core::sdf::extract_sdf_field(
                    grid.origin,
                    max_corner,
                    grid.voxel_size,
                    move |p| thr - sample_grid.sample(p) as f64,
                    1,
                    1,
                )?)
            })
}

pub(super) fn eval_sdf_sphere_volume(
    _graph: &GeometryNodeGraph,
    _node_id: &str,
    kind: &GeoNodeKind,
    _external: &BTreeMap<String, PolyMesh>,
    _visiting: &mut BTreeSet<String>,
    _cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::SdfSphereVolume { center,
                radius,
                voxel_size,
                padding, } = kind else { unreachable!() };
    Ok(    {
                let voxel = (*voxel_size).clamp(0.005, 10.0);
                let r = (*radius).max(1e-6);
                let c = Vec3::new(center[0], center[1], center[2]);
                let pad = (*padding).max(0.0);
                let origin = Vec3::new(c.x - r - pad, c.y - r - pad, c.z - r - pad);
                let dims = [
                    (((2.0 * (r + pad)) / voxel).ceil() as usize).clamp(1, 64),
                    (((2.0 * (r + pad)) / voxel).ceil() as usize).clamp(1, 64),
                    (((2.0 * (r + pad)) / voxel).ceil() as usize).clamp(1, 64),
                ];
                let mut density = Vec::with_capacity(dims[0] * dims[1] * dims[2]);
                for iz in 0..dims[2] {
                    for iy in 0..dims[1] {
                        for ix in 0..dims[0] {
                            let p = Vec3::new(
                                origin.x + (ix as f64 + 0.5) * voxel,
                                origin.y + (iy as f64 + 0.5) * voxel,
                                origin.z + (iz as f64 + 0.5) * voxel,
                            );
                            let d = (p - c).len() - r;
                            let t = (0.5 - d / (2.0 * voxel)).clamp(0.0, 1.0);
                            density.push((t * t * (3.0 - 2.0 * t)) as f32);
                        }
                    }
                }
                GeoValue::Volume(
                    crate::core::model::geometry_set::VolumeGrid::new(origin, voxel, dims, density)?,
                )
            })
}

pub(super) fn eval_sdf_box_volume(
    _graph: &GeometryNodeGraph,
    _node_id: &str,
    kind: &GeoNodeKind,
    _external: &BTreeMap<String, PolyMesh>,
    _visiting: &mut BTreeSet<String>,
    _cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::SdfBoxVolume { min,
                max,
                voxel_size,
                padding, } = kind else { unreachable!() };
    Ok(    {
                let voxel = (*voxel_size).clamp(0.005, 10.0);
                let bmin = Vec3::new(min[0], min[1], min[2]);
                let bmax = Vec3::new(max[0], max[1], max[2]);
                let pad = (*padding).max(0.0);
                let origin = Vec3::new(bmin.x - pad, bmin.y - pad, bmin.z - pad);
                let span = bmax - bmin + Vec3::new(pad * 2.0, pad * 2.0, pad * 2.0);
                let dims = [
                    ((span.x / voxel).ceil() as usize).clamp(1, 64),
                    ((span.y / voxel).ceil() as usize).clamp(1, 64),
                    ((span.z / voxel).ceil() as usize).clamp(1, 64),
                ];
                let half = (bmax - bmin) * 0.5;
                let center = (bmin + bmax) * 0.5;
                let mut density = Vec::with_capacity(dims[0] * dims[1] * dims[2]);
                for iz in 0..dims[2] {
                    for iy in 0..dims[1] {
                        for ix in 0..dims[0] {
                            let p = Vec3::new(
                                origin.x + (ix as f64 + 0.5) * voxel,
                                origin.y + (iy as f64 + 0.5) * voxel,
                                origin.z + (iz as f64 + 0.5) * voxel,
                            );
                            // Axis-aligned box SDF.
                            let q = Vec3::new(
                                (p.x - center.x).abs() - half.x,
                                (p.y - center.y).abs() - half.y,
                                (p.z - center.z).abs() - half.z,
                            );
                            let outside = Vec3::new(q.x.max(0.0), q.y.max(0.0), q.z.max(0.0)).len();
                            let inside = q.x.max(q.y).max(q.z).min(0.0);
                            let d = outside + inside;
                            let t = (0.5 - d / (2.0 * voxel)).clamp(0.0, 1.0);
                            density.push((t * t * (3.0 - 2.0 * t)) as f32);
                        }
                    }
                }
                GeoValue::Volume(
                    crate::core::model::geometry_set::VolumeGrid::new(origin, voxel, dims, density)?,
                )
            })
}
