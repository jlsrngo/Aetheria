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
    let grid = match graph.eval_node(volume, external, visiting, cache)? {
        GeoValue::Volume(grid) => grid,
        GeoValue::SparseVolume(sg) => sg.to_dense()?,
        _ => return Err(format!("[CHECK] VolumeToMesh '{node_id}' expected Volume input")),
    };
    let max_corner = Vec3::new(
        grid.origin.x + grid.dims[0] as f64 * grid.voxel_size,
        grid.origin.y + grid.dims[1] as f64 * grid.voxel_size,
        grid.origin.z + grid.dims[2] as f64 * grid.voxel_size,
    );
    let sample_grid = grid.clone();
    let thr = *threshold;
    Ok(GeoValue::Mesh(crate::core::sdf::extract_sdf_field(
        grid.origin,
        max_corner,
        grid.voxel_size,
        move |p| thr - sample_grid.sample(p) as f64,
        1,
        1,
    )?))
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

use crate::core::model::geometry_set::{SparseVolumeGrid, VolumeGrid};

fn require_volume(
    graph: &GeometryNodeGraph,
    input: &str,
    node_id: &str,
    op_name: &str,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<VolumeGrid, String> {
    match graph.eval_node(input, external, visiting, cache)? {
        GeoValue::Volume(grid) => Ok(grid),
        GeoValue::SparseVolume(sg) => sg.to_dense(),
        _ => Err(format!("[CHECK] {op_name} '{node_id}' expected Volume input")),
    }
}

pub(super) fn eval_to_sparse_volume(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::ToSparseVolume { volume, tolerance } = kind else { unreachable!() };
    match graph.eval_node(volume, external, visiting, cache)? {
        GeoValue::SparseVolume(mut sg) => {
            sg.prune((*tolerance).abs());
            Ok(GeoValue::SparseVolume(sg))
        }
        GeoValue::Volume(grid) => Ok(GeoValue::SparseVolume(SparseVolumeGrid::from_dense(
            &grid,
            *tolerance,
        )?)),
        _ => Err(format!(
            "[CHECK] ToSparseVolume '{node_id}' expected Volume or SparseVolume input"
        )),
    }
}

pub(super) fn eval_to_dense_volume(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::ToDenseVolume { volume } = kind else { unreachable!() };
    match graph.eval_node(volume, external, visiting, cache)? {
        GeoValue::Volume(grid) => Ok(GeoValue::Volume(grid)),
        GeoValue::SparseVolume(sg) => Ok(GeoValue::Volume(sg.to_dense()?)),
        _ => Err(format!(
            "[CHECK] ToDenseVolume '{node_id}' expected Volume or SparseVolume input"
        )),
    }
}

#[inline]
fn grid_idx(dims: [usize; 3], x: usize, y: usize, z: usize) -> usize {
    x + dims[0] * (y + dims[1] * z)
}

#[inline]
fn at_clamped(g: &VolumeGrid, x: isize, y: isize, z: isize) -> f32 {
    if g.dims.iter().any(|&d| d == 0) {
        return 0.0;
    }
    let cx = x.clamp(0, (g.dims[0] - 1) as isize) as usize;
    let cy = y.clamp(0, (g.dims[1] - 1) as isize) as usize;
    let cz = z.clamp(0, (g.dims[2] - 1) as isize) as usize;
    g.density[grid_idx(g.dims, cx, cy, cz)]
}

#[inline]
fn voxel_pos(g: &VolumeGrid, x: usize, y: usize, z: usize) -> Vec3 {
    Vec3::new(
        g.origin.x + (x as f64 + 0.5) * g.voxel_size,
        g.origin.y + (y as f64 + 0.5) * g.voxel_size,
        g.origin.z + (z as f64 + 0.5) * g.voxel_size,
    )
}

/// Min/max over the 8 donor voxels of the trilinear cell containing world
/// position `p` (MacCormack overshoot limiter, audit B6). Voxel centers sit
/// at `(i + 0.5) * voxel_size`, matching `voxel_pos`.
fn donor_range(g: &VolumeGrid, p: Vec3) -> (f32, f32) {
    let to_grid = |w: f64, origin: f64| (w - origin) / g.voxel_size - 0.5;
    let base = |w: f64, origin: f64, dim: usize| -> isize {
        if dim == 0 {
            0
        } else {
            to_grid(w, origin).floor().clamp(0.0, (dim.saturating_sub(2)) as f64) as isize
        }
    };
    let x0 = base(p.x, g.origin.x, g.dims[0]);
    let y0 = base(p.y, g.origin.y, g.dims[1]);
    let z0 = base(p.z, g.origin.z, g.dims[2]);
    let mut lo = f32::INFINITY;
    let mut hi = f32::NEG_INFINITY;
    for dz in 0..=1isize {
        for dy in 0..=1isize {
            for dx in 0..=1isize {
                let v = at_clamped(g, x0 + dx, y0 + dy, z0 + dz);
                lo = lo.min(v);
                hi = hi.max(v);
            }
        }
    }
    (lo, hi)
}

fn convolve_3x3x3(g: &VolumeGrid, median: bool) -> Result<VolumeGrid, String> {
    let [nx, ny, nz] = g.dims;
    let mut out = vec![0.0f32; g.density.len()];
    let mut win = Vec::with_capacity(27);
    for z in 0..nz {
        for y in 0..ny {
            for x in 0..nx {
                win.clear();
                let mut sum = 0.0f32;
                for dz in -1..=1 {
                    for dy in -1..=1 {
                        for dx in -1..=1 {
                            let v = at_clamped(g, x as isize + dx, y as isize + dy, z as isize + dz);
                            win.push(v);
                            sum += v;
                        }
                    }
                }
                let val = if median {
                    win.sort_by(|a, b| a.total_cmp(b));
                    win[win.len() / 2]
                } else {
                    sum / 27.0
                };
                out[grid_idx(g.dims, x, y, z)] = val;
            }
        }
    }
    VolumeGrid::new(g.origin, g.voxel_size, g.dims, out)
}

fn morph_6nbr(g: &VolumeGrid, dilate: bool, iterations: usize) -> Result<VolumeGrid, String> {
    let [nx, ny, nz] = g.dims;
    let mut cur = g.clone();
    let iters = iterations.clamp(1, 32);
    let nbrs: [(isize, isize, isize); 7] = [
        (0, 0, 0),
        (-1, 0, 0),
        (1, 0, 0),
        (0, -1, 0),
        (0, 1, 0),
        (0, 0, -1),
        (0, 0, 1),
    ];
    for _ in 0..iters {
        let mut next = vec![0.0f32; cur.density.len()];
        for z in 0..nz {
            for y in 0..ny {
                for x in 0..nx {
                    let mut best = at_clamped(&cur, x as isize, y as isize, z as isize);
                    for &(dx, dy, dz) in &nbrs[1..] {
                        let v = at_clamped(&cur, x as isize + dx, y as isize + dy, z as isize + dz);
                        best = if dilate { best.max(v) } else { best.min(v) };
                    }
                    next[grid_idx(cur.dims, x, y, z)] = best;
                }
            }
        }
        cur = VolumeGrid::new(cur.origin, cur.voxel_size, cur.dims, next)?;
    }
    Ok(cur)
}

pub(super) fn eval_grid_advect(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::GridAdvect {
        volume,
        velocity,
        dt,
    } = kind
    else {
        unreachable!()
    };
    if !dt.is_finite() || velocity.iter().any(|v| !v.is_finite()) {
        return Err(format!(
            "[CHECK] GridAdvect '{node_id}': velocity and dt must be finite"
        ));
    }
    let vel = Vec3::new(velocity[0], velocity[1], velocity[2]);
    match graph.eval_node(volume, external, visiting, cache)? {
        GeoValue::SparseVolume(sg) => Ok(GeoValue::SparseVolume(advect_sparse_maccormack(&sg, vel, *dt)?)),
        GeoValue::Volume(g) => Ok(GeoValue::Volume(advect_maccormack(&g, vel, *dt)?)),
        _ => Err(format!("[CHECK] GridAdvect '{node_id}' expected Volume or SparseVolume input")),
    }
}

fn sparse_voxel_pos(sg: &SparseVolumeGrid, ix: i32, iy: i32, iz: i32) -> Vec3 {
    Vec3::new(
        sg.origin.x + (ix as f64 + 0.5) * sg.voxel_size,
        sg.origin.y + (iy as f64 + 0.5) * sg.voxel_size,
        sg.origin.z + (iz as f64 + 0.5) * sg.voxel_size,
    )
}

fn sparse_donor_range(sg: &SparseVolumeGrid, p: Vec3) -> (f32, f32) {
    let gx = (p.x - sg.origin.x) / sg.voxel_size - 0.5;
    let gy = (p.y - sg.origin.y) / sg.voxel_size - 0.5;
    let gz = (p.z - sg.origin.z) / sg.voxel_size - 0.5;
    let x0 = gx.floor() as i32;
    let y0 = gy.floor() as i32;
    let z0 = gz.floor() as i32;
    let mut lo = f32::INFINITY;
    let mut hi = f32::NEG_INFINITY;
    for dz in 0..=1 {
        for dy in 0..=1 {
            for dx in 0..=1 {
                let v = sg.get_voxel(x0 + dx, y0 + dy, z0 + dz);
                lo = lo.min(v);
                hi = hi.max(v);
            }
        }
    }
    (lo, hi)
}

/// Sparse-native MacCormack advection directly over active 8x8x8 bricks
/// without ever densifying the grid (`to_dense()`).
fn advect_sparse_maccormack(sg: &SparseVolumeGrid, vel: Vec3, dt: f64) -> Result<SparseVolumeGrid, String> {
    let shift = vel * dt;
    let brick_world = 8.0 * sg.voxel_size;
    let sbx = shift.x / brick_world;
    let sby = shift.y / brick_world;
    let sbz = shift.z / brick_world;
    let (dx0, dx1) = (sbx.floor() as i32 - 1, sbx.ceil() as i32 + 1);
    let (dy0, dy1) = (sby.floor() as i32 - 1, sby.ceil() as i32 + 1);
    let (dz0, dz1) = (sbz.floor() as i32 - 1, sbz.ceil() as i32 + 1);

    let mut target_bricks: BTreeSet<(i32, i32, i32)> = BTreeSet::new();
    for &(bx, by, bz) in sg.bricks.keys() {
        for dz in dz0..=dz1 {
            for dy in dy0..=dy1 {
                for dx in dx0..=dx1 {
                    target_bricks.insert((bx + dx, by + dy, bz + dz));
                }
            }
        }
    }

    let mut fwd_sg = SparseVolumeGrid::new(sg.origin, sg.voxel_size, sg.background)?;
    let mut bounds: BTreeMap<(i32, i32, i32), Vec<(f32, f32)>> = BTreeMap::new();
    for &(bx, by, bz) in &target_bricks {
        let mut b_vals = vec![sg.background; SparseVolumeGrid::BRICK_CELLS];
        let mut b_rng = vec![(sg.background, sg.background); SparseVolumeGrid::BRICK_CELLS];
        let mut active = false;
        for lz in 0..8 {
            for ly in 0..8 {
                for lx in 0..8 {
                    let ix = bx * 8 + lx;
                    let iy = by * 8 + ly;
                    let iz = bz * 8 + lz;
                    let p = sparse_voxel_pos(sg, ix, iy, iz) - shift;
                    let v = sg.sample(p);
                    let rng = sparse_donor_range(sg, p);
                    let idx = (lx + 8 * (ly + 8 * lz)) as usize;
                    b_vals[idx] = v;
                    b_rng[idx] = rng;
                    if (v - sg.background).abs() > 1e-6 || (sg.get_voxel(ix, iy, iz) - sg.background).abs() > 1e-6 {
                        active = true;
                    }
                }
            }
        }
        if active {
            fwd_sg.bricks.insert((bx, by, bz), b_vals);
            bounds.insert((bx, by, bz), b_rng);
        }
    }

    let mut out_sg = SparseVolumeGrid::new(sg.origin, sg.voxel_size, sg.background)?;
    for (&bkey, fwd_brick) in &fwd_sg.bricks {
        let (bx, by, bz) = bkey;
        let rng_brick = &bounds[&bkey];
        let mut out_brick = vec![sg.background; SparseVolumeGrid::BRICK_CELLS];
        for lz in 0..8 {
            for ly in 0..8 {
                for lx in 0..8 {
                    let ix = bx * 8 + lx;
                    let iy = by * 8 + ly;
                    let iz = bz * 8 + lz;
                    let idx = (lx + 8 * (ly + 8 * lz)) as usize;
                    let back = fwd_sg.sample(sparse_voxel_pos(sg, ix, iy, iz) + shift);
                    let corrected = fwd_brick[idx] + 0.5 * (sg.get_voxel(ix, iy, iz) - back);
                    let (lo, hi) = rng_brick[idx];
                    out_brick[idx] = corrected.clamp(lo, hi);
                }
            }
        }
        out_sg.bricks.insert(bkey, out_brick);
    }
    out_sg.prune(1e-6);
    Ok(out_sg)
}

/// MacCormack (predictor-corrector) semi-Lagrangian advection by constant
/// velocity (audit B6): forward advect, advect back, add half the
/// round-trip error back. Corrected values are clamped to the forward
/// donor-cell min/max to prevent overshoot. Blender's
/// `node_geo_grid_advect` uses this BFECC/MacCormack family (instead of
/// the single Euler backtrace used here previously).
fn advect_maccormack(g: &VolumeGrid, vel: Vec3, dt: f64) -> Result<VolumeGrid, String> {
    let shift = vel * dt;
    let [nx, ny, nz] = g.dims;
    let mut fwd = vec![0.0f32; g.density.len()];
    let mut lo = vec![0.0f32; g.density.len()];
    let mut hi = vec![0.0f32; g.density.len()];
    for z in 0..nz {
        for y in 0..ny {
            for x in 0..nx {
                let p = voxel_pos(g, x, y, z) - shift;
                let idx = grid_idx(g.dims, x, y, z);
                fwd[idx] = g.sample(p);
                let (l, h) = donor_range(g, p);
                lo[idx] = l;
                hi[idx] = h;
            }
        }
    }
    let g_fwd = VolumeGrid::new(g.origin, g.voxel_size, g.dims, fwd.clone())?;
    let mut out = vec![0.0f32; g.density.len()];
    for z in 0..nz {
        for y in 0..ny {
            for x in 0..nx {
                let idx = grid_idx(g.dims, x, y, z);
                let back = g_fwd.sample(voxel_pos(g, x, y, z) + shift);
                let corrected = fwd[idx] + 0.5 * (g.density[idx] - back);
                out[idx] = corrected.clamp(lo[idx], hi[idx]);
            }
        }
    }
    VolumeGrid::new(g.origin, g.voxel_size, g.dims, out)
}

pub(super) fn eval_grid_clip(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::GridClip { volume, min, max } = kind else {
        unreachable!()
    };
    if !min.is_finite() || !max.is_finite() {
        return Err(format!("[CHECK] GridClip '{node_id}': bounds must be finite"));
    }
    let g = require_volume(graph, volume, node_id, "GridClip", external, visiting, cache)?;
    let (lo, hi) = (min.min(*max), min.max(*max));
    let out: Vec<f32> = g.density.iter().map(|v| v.clamp(lo, hi)).collect();
    Ok(GeoValue::Volume(VolumeGrid::new(
        g.origin,
        g.voxel_size,
        g.dims,
        out,
    )?))
}

pub(super) fn eval_grid_curl(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::GridCurl { vx, vy, vz } = kind else {
        unreachable!()
    };
    let gx = require_volume(graph, vx, node_id, "GridCurl", external, visiting, cache)?;
    let gy = require_volume(graph, vy, node_id, "GridCurl", external, visiting, cache)?;
    let gz = require_volume(graph, vz, node_id, "GridCurl", external, visiting, cache)?;
    let [nx, ny, nz] = gx.dims;
    let h = gx.voxel_size as f32;
    let inv2h = 0.5 / h.max(1e-6);
    let mut out = vec![0.0f32; gx.density.len()];
    for z in 0..nz {
        for y in 0..ny {
            for x in 0..nx {
                let p = voxel_pos(&gx, x, y, z);
                let dx_step = Vec3::new(gx.voxel_size, 0.0, 0.0);
                let dy_step = Vec3::new(0.0, gx.voxel_size, 0.0);
                let dz_step = Vec3::new(0.0, 0.0, gx.voxel_size);
                let dw_dy = (gz.sample(p + dy_step) - gz.sample(p - dy_step)) * inv2h;
                let dv_dz = (gy.sample(p + dz_step) - gy.sample(p - dz_step)) * inv2h;
                let du_dz = (gx.sample(p + dz_step) - gx.sample(p - dz_step)) * inv2h;
                let dw_dx = (gz.sample(p + dx_step) - gz.sample(p - dx_step)) * inv2h;
                let dv_dx = (gy.sample(p + dx_step) - gy.sample(p - dx_step)) * inv2h;
                let du_dy = (gx.sample(p + dy_step) - gx.sample(p - dy_step)) * inv2h;
                let cx = dw_dy - dv_dz;
                let cy = du_dz - dw_dx;
                let cz = dv_dx - du_dy;
                out[grid_idx(gx.dims, x, y, z)] = (cx * cx + cy * cy + cz * cz).sqrt();
            }
        }
    }
    Ok(GeoValue::Volume(VolumeGrid::new(
        gx.origin,
        gx.voxel_size,
        gx.dims,
        out,
    )?))
}

pub(super) fn eval_grid_divergence(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::GridDivergence { vx, vy, vz } = kind else {
        unreachable!()
    };
    let gx = require_volume(graph, vx, node_id, "GridDivergence", external, visiting, cache)?;
    let gy = require_volume(graph, vy, node_id, "GridDivergence", external, visiting, cache)?;
    let gz = require_volume(graph, vz, node_id, "GridDivergence", external, visiting, cache)?;
    let [nx, ny, nz] = gx.dims;
    let inv2h = 0.5 / (gx.voxel_size as f32).max(1e-6);
    let mut out = vec![0.0f32; gx.density.len()];
    for z in 0..nz {
        for y in 0..ny {
            for x in 0..nx {
                let p = voxel_pos(&gx, x, y, z);
                let du_dx = (gx.sample(p + Vec3::new(gx.voxel_size, 0.0, 0.0))
                    - gx.sample(p - Vec3::new(gx.voxel_size, 0.0, 0.0)))
                    * inv2h;
                let dv_dy = (gy.sample(p + Vec3::new(0.0, gx.voxel_size, 0.0))
                    - gy.sample(p - Vec3::new(0.0, gx.voxel_size, 0.0)))
                    * inv2h;
                let dw_dz = (gz.sample(p + Vec3::new(0.0, 0.0, gx.voxel_size))
                    - gz.sample(p - Vec3::new(0.0, 0.0, gx.voxel_size)))
                    * inv2h;
                out[grid_idx(gx.dims, x, y, z)] = du_dx + dv_dy + dw_dz;
            }
        }
    }
    Ok(GeoValue::Volume(VolumeGrid::new(
        gx.origin,
        gx.voxel_size,
        gx.dims,
        out,
    )?))
}

pub(super) fn eval_grid_gradient(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::GridGradient { volume, axis } = kind else {
        unreachable!()
    };
    let g = require_volume(graph, volume, node_id, "GridGradient", external, visiting, cache)?;
    let [nx, ny, nz] = g.dims;
    let inv2h = 0.5 / (g.voxel_size as f32).max(1e-6);
    let mode = axis.to_ascii_lowercase();
    let mut out = vec![0.0f32; g.density.len()];
    for z in 0..nz {
        for y in 0..ny {
            for x in 0..nx {
                let (xi, yi, zi) = (x as isize, y as isize, z as isize);
                let gx = (at_clamped(&g, xi + 1, yi, zi) - at_clamped(&g, xi - 1, yi, zi)) * inv2h;
                let gy = (at_clamped(&g, xi, yi + 1, zi) - at_clamped(&g, xi, yi - 1, zi)) * inv2h;
                let gz = (at_clamped(&g, xi, yi, zi + 1) - at_clamped(&g, xi, yi, zi - 1)) * inv2h;
                let val = match mode.as_str() {
                    "x" => gx,
                    "y" => gy,
                    "z" => gz,
                    "magnitude" | "mag" | "length" => (gx * gx + gy * gy + gz * gz).sqrt(),
                    _ => {
                        return Err(format!(
                            "[CHECK] GridGradient '{node_id}': unknown axis '{axis}' (use x|y|z|magnitude)"
                        ));
                    }
                };
                out[grid_idx(g.dims, x, y, z)] = val;
            }
        }
    }
    Ok(GeoValue::Volume(VolumeGrid::new(
        g.origin,
        g.voxel_size,
        g.dims,
        out,
    )?))
}

pub(super) fn eval_grid_laplacian(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::GridLaplacian { volume } = kind else {
        unreachable!()
    };
    let g = require_volume(graph, volume, node_id, "GridLaplacian", external, visiting, cache)?;
    let [nx, ny, nz] = g.dims;
    let h2 = ((g.voxel_size * g.voxel_size) as f32).max(1e-12);
    let mut out = vec![0.0f32; g.density.len()];
    for z in 0..nz {
        for y in 0..ny {
            for x in 0..nx {
                let (xi, yi, zi) = (x as isize, y as isize, z as isize);
                let c = at_clamped(&g, xi, yi, zi);
                let s = at_clamped(&g, xi + 1, yi, zi)
                    + at_clamped(&g, xi - 1, yi, zi)
                    + at_clamped(&g, xi, yi + 1, zi)
                    + at_clamped(&g, xi, yi - 1, zi)
                    + at_clamped(&g, xi, yi, zi + 1)
                    + at_clamped(&g, xi, yi, zi - 1);
                out[grid_idx(g.dims, x, y, z)] = (s - 6.0 * c) / h2;
            }
        }
    }
    Ok(GeoValue::Volume(VolumeGrid::new(
        g.origin,
        g.voxel_size,
        g.dims,
        out,
    )?))
}

pub(super) fn eval_grid_mean(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::GridMean { volume, iterations } = kind else {
        unreachable!()
    };
    let mut g = require_volume(graph, volume, node_id, "GridMean", external, visiting, cache)?;
    for _ in 0..(*iterations).clamp(1, 16) {
        g = convolve_3x3x3(&g, false)?;
    }
    Ok(GeoValue::Volume(g))
}

pub(super) fn eval_grid_median(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::GridMedian { volume } = kind else {
        unreachable!()
    };
    let g = require_volume(graph, volume, node_id, "GridMedian", external, visiting, cache)?;
    Ok(GeoValue::Volume(convolve_3x3x3(&g, true)?))
}

pub(super) fn eval_grid_poisson(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::GridPoisson { rhs, iterations } = kind else {
        unreachable!()
    };
    let r = require_volume(graph, rhs, node_id, "GridPoisson", external, visiting, cache)?;
    let [nx, ny, nz] = r.dims;
    let h2 = (r.voxel_size * r.voxel_size) as f32;
    let mut u = vec![0.0f32; r.density.len()];
    let mut next = vec![0.0f32; r.density.len()];
    let get = |buf: &[f32], x: isize, y: isize, z: isize| -> f32 {
        if x < 0 || y < 0 || z < 0 || x >= nx as isize || y >= ny as isize || z >= nz as isize {
            0.0
        } else {
            buf[grid_idx(r.dims, x as usize, y as usize, z as usize)]
        }
    };
    for _ in 0..(*iterations).clamp(1, 256) {
        for z in 0..nz {
            for y in 0..ny {
                for x in 0..nx {
                    let (xi, yi, zi) = (x as isize, y as isize, z as isize);
                    let sum6 = get(&u, xi + 1, yi, zi)
                        + get(&u, xi - 1, yi, zi)
                        + get(&u, xi, yi + 1, zi)
                        + get(&u, xi, yi - 1, zi)
                        + get(&u, xi, yi, zi + 1)
                        + get(&u, xi, yi, zi - 1);
                    let idx = grid_idx(r.dims, x, y, z);
                    next[idx] = (sum6 - h2 * r.density[idx]) / 6.0;
                }
            }
        }
        u.copy_from_slice(&next);
    }
    Ok(GeoValue::Volume(VolumeGrid::new(
        r.origin,
        r.voxel_size,
        r.dims,
        u,
    )?))
}

pub(super) fn eval_grid_prune(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::GridPrune { volume, threshold } = kind else {
        unreachable!()
    };
    if !threshold.is_finite() || *threshold < 0.0 {
        return Err(format!(
            "[CHECK] GridPrune '{node_id}': threshold must be finite and >= 0"
        ));
    }
    match graph.eval_node(volume, external, visiting, cache)? {
        GeoValue::SparseVolume(mut sg) => {
            sg.prune(*threshold);
            Ok(GeoValue::SparseVolume(sg))
        }
        GeoValue::Volume(g) => {
            let out: Vec<f32> = g
                .density
                .iter()
                .map(|&v| if v.abs() < *threshold { 0.0 } else { v })
                .collect();
            Ok(GeoValue::Volume(VolumeGrid::new(
                g.origin,
                g.voxel_size,
                g.dims,
                out,
            )?))
        }
        _ => Err(format!("[CHECK] GridPrune '{node_id}' expected Volume or SparseVolume input")),
    }
}

pub(super) fn eval_grid_dilate(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::GridDilate { volume, iterations } = kind else {
        unreachable!()
    };
    let g = require_volume(graph, volume, node_id, "GridDilate", external, visiting, cache)?;
    Ok(GeoValue::Volume(morph_6nbr(&g, true, *iterations)?))
}

pub(super) fn eval_grid_erode(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::GridErode { volume, iterations } = kind else {
        unreachable!()
    };
    let g = require_volume(graph, volume, node_id, "GridErode", external, visiting, cache)?;
    Ok(GeoValue::Volume(morph_6nbr(&g, false, *iterations)?))
}

pub(super) fn eval_grid_topology_boolean(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::GridTopologyBoolean { a, b, op } = kind else {
        unreachable!()
    };
    let ga = require_volume(graph, a, node_id, "GridTopologyBoolean", external, visiting, cache)?;
    let gb = require_volume(graph, b, node_id, "GridTopologyBoolean", external, visiting, cache)?;
    let signed_sdf = ga.density.iter().any(|&v| v < 0.0) || gb.density.iter().any(|&v| v < 0.0);
    let [nx, ny, nz] = ga.dims;
    let mode = op.to_ascii_lowercase();
    let mut out = vec![0.0f32; ga.density.len()];
    for z in 0..nz {
        for y in 0..ny {
            for x in 0..nx {
                let va = ga.density[grid_idx(ga.dims, x, y, z)];
                let vb = gb.sample(voxel_pos(&ga, x, y, z));
                let res = if signed_sdf {
                    match mode.as_str() {
                        "union" => va.min(vb),
                        "intersect" => va.max(vb),
                        "difference" | "diff" | "sub" => va.max(-vb),
                        _ => {
                            return Err(format!(
                                "[CHECK] GridTopologyBoolean '{node_id}': unknown op '{op}' (use union|intersect|difference)"
                            ));
                        }
                    }
                } else {
                    match mode.as_str() {
                        "union" => va.max(vb),
                        "intersect" => va.min(vb),
                        "difference" | "diff" | "sub" => (va - vb).max(0.0),
                        _ => {
                            return Err(format!(
                                "[CHECK] GridTopologyBoolean '{node_id}': unknown op '{op}' (use union|intersect|difference)"
                            ));
                        }
                    }
                };
                out[grid_idx(ga.dims, x, y, z)] = res;
            }
        }
    }
    Ok(GeoValue::Volume(VolumeGrid::new(
        ga.origin,
        ga.voxel_size,
        ga.dims,
        out,
    )?))
}

pub(super) fn eval_grid_sample(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::GridSample { volume, position } = kind else {
        unreachable!()
    };
    if position.iter().any(|v| !v.is_finite()) {
        return Err(format!("[CHECK] GridSample '{node_id}': position must be finite"));
    }
    let p = Vec3::new(position[0], position[1], position[2]);
    match graph.eval_node(volume, external, visiting, cache)? {
        GeoValue::SparseVolume(sg) => Ok(GeoValue::Float(sg.sample(p) as f64)),
        GeoValue::Volume(g) => Ok(GeoValue::Float(g.sample(p) as f64)),
        _ => Err(format!("[CHECK] GridSample '{node_id}' expected Volume or SparseVolume input")),
    }
}

pub(super) fn eval_grid_voxel_info(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::GridVoxelInfo { volume } = kind else {
        unreachable!()
    };
    match graph.eval_node(volume, external, visiting, cache)? {
        GeoValue::SparseVolume(sg) => Ok(GeoValue::Float(sg.active_voxel_count() as f64)),
        GeoValue::Volume(g) => {
            let active = g.density.iter().filter(|&&v| v.abs() > 1e-6).count();
            Ok(GeoValue::Float(active as f64))
        }
        _ => Err(format!("[CHECK] GridVoxelInfo '{node_id}' expected Volume or SparseVolume input")),
    }
}

pub(super) fn eval_grid_resample(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::GridResample { volume, voxel_size } = kind else {
        unreachable!()
    };
    if !voxel_size.is_finite() || *voxel_size <= 0.0 {
        return Err(format!(
            "[CHECK] GridResample '{node_id}': voxel_size must be positive and finite"
        ));
    }
    let g = require_volume(graph, volume, node_id, "GridResample", external, visiting, cache)?;
    let new_vs = (*voxel_size).clamp(0.005, 10.0);
    let span = Vec3::new(
        g.dims[0] as f64 * g.voxel_size,
        g.dims[1] as f64 * g.voxel_size,
        g.dims[2] as f64 * g.voxel_size,
    );
    let dims = [
        ((span.x / new_vs).ceil() as usize).clamp(1, 64),
        ((span.y / new_vs).ceil() as usize).clamp(1, 64),
        ((span.z / new_vs).ceil() as usize).clamp(1, 64),
    ];
    let mut out = Vec::with_capacity(dims[0] * dims[1] * dims[2]);
    for z in 0..dims[2] {
        for y in 0..dims[1] {
            for x in 0..dims[0] {
                let p = Vec3::new(
                    g.origin.x + (x as f64 + 0.5) * new_vs,
                    g.origin.y + (y as f64 + 0.5) * new_vs,
                    g.origin.z + (z as f64 + 0.5) * new_vs,
                );
                out.push(g.sample(p));
            }
        }
    }
    Ok(GeoValue::Volume(VolumeGrid::new(
        g.origin,
        new_vs,
        dims,
        out,
    )?))
}

pub(super) fn eval_grid_math(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::GridMath { a, b, op, scalar } = kind else {
        unreachable!()
    };
    if !scalar.is_finite() {
        return Err(format!("[CHECK] GridMath '{node_id}': scalar must be finite"));
    }
    let ga = require_volume(graph, a, node_id, "GridMath", external, visiting, cache)?;
    let gb = match b {
        Some(bid) => Some(require_volume(graph, bid, node_id, "GridMath", external, visiting, cache)?),
        None => None,
    };
    let [nx, ny, nz] = ga.dims;
    let mode = op.to_ascii_lowercase();
    let mut out = vec![0.0f32; ga.density.len()];
    for z in 0..nz {
        for y in 0..ny {
            for x in 0..nx {
                let va = ga.density[grid_idx(ga.dims, x, y, z)];
                let vb = match &gb {
                    Some(bg) => bg.sample(voxel_pos(&ga, x, y, z)),
                    None => *scalar,
                };
                let res = match mode.as_str() {
                    "add" => va + vb,
                    "sub" => va - vb,
                    "mul" => va * vb,
                    "max" => va.max(vb),
                    "min" => va.min(vb),
                    "invert" => 1.0 - va,
                    _ => {
                        return Err(format!(
                            "[CHECK] GridMath '{node_id}': unknown op '{op}' (use add|sub|mul|max|min|invert)"
                        ));
                    }
                };
                out[grid_idx(ga.dims, x, y, z)] = res;
            }
        }
    }
    Ok(GeoValue::Volume(VolumeGrid::new(
        ga.origin,
        ga.voxel_size,
        ga.dims,
        out,
    )?))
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


// --- K-SIM17 remainder grid/SDF ops ---

fn volume_out(g: &VolumeGrid, density: Vec<f32>) -> Result<GeoValue, String> {
    Ok(GeoValue::Volume(VolumeGrid::new(g.origin, g.voxel_size, g.dims, density)?))
}

fn grid_dims_for_bounds(min: [f64; 3], max: [f64; 3], voxel: f64) -> [usize; 3] {
    [
        (((max[0] - min[0]) / voxel).ceil() as usize).clamp(1, 64),
        (((max[1] - min[1]) / voxel).ceil() as usize).clamp(1, 64),
        (((max[2] - min[2]) / voxel).ceil() as usize).clamp(1, 64),
    ]
}

pub(super) fn eval_grid_deactivate(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::GridDeactivate { volume, threshold } = kind else { unreachable!() };
    let thr = *threshold;
    match graph.eval_node(volume, external, visiting, cache)? {
        GeoValue::SparseVolume(mut sg) => {
            let bg = sg.background;
            for brick in sg.bricks.values_mut() {
                for v in brick.iter_mut() {
                    if v.abs() <= thr {
                        *v = bg;
                    }
                }
            }
            sg.prune(1e-12);
            Ok(GeoValue::SparseVolume(sg))
        }
        GeoValue::Volume(g) => {
            let out: Vec<f32> = g.density.iter().map(|v| if v.abs() <= thr { 0.0 } else { *v }).collect();
            volume_out(&g, out)
        }
        _ => Err(format!("[CHECK] GridDeactivate '{node_id}' expected Volume or SparseVolume input")),
    }
}

pub(super) fn eval_grid_to_points(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::GridToPoints { volume, threshold } = kind else { unreachable!() };
    let thr = *threshold;
    match graph.eval_node(volume, external, visiting, cache)? {
        GeoValue::SparseVolume(sg) => {
            let mut pts = Vec::new();
            for (&(bx, by, bz), brick) in &sg.bricks {
                for lz in 0..8 {
                    for ly in 0..8 {
                        for lx in 0..8 {
                            let v = brick[(lx + 8 * (ly + 8 * lz)) as usize];
                            if v > thr {
                                pts.push(PointSample {
                                    pos: sparse_voxel_pos(&sg, bx * 8 + lx, by * 8 + ly, bz * 8 + lz),
                                    normal: Vec3::Z,
                                    yaw_rad: 0.0,
                                });
                            }
                        }
                    }
                }
            }
            Ok(GeoValue::Points(pts))
        }
        GeoValue::Volume(g) => {
            let mut pts = Vec::new();
            for z in 0..g.dims[2] {
                for y in 0..g.dims[1] {
                    for x in 0..g.dims[0] {
                        if g.density[grid_idx(g.dims, x, y, z)] > thr {
                            pts.push(PointSample {
                                pos: voxel_pos(&g, x, y, z),
                                normal: Vec3::Z,
                                yaw_rad: 0.0,
                            });
                        }
                    }
                }
            }
            Ok(GeoValue::Points(pts))
        }
        _ => Err(format!("[CHECK] GridToPoints '{node_id}' expected Volume or SparseVolume input")),
    }
}

pub(super) fn eval_volume_cube(
    _graph: &GeometryNodeGraph,
    _node_id: &str,
    kind: &GeoNodeKind,
    _external: &BTreeMap<String, PolyMesh>,
    _visiting: &mut BTreeSet<String>,
    _cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::VolumeCube { center, size, voxel_size, value } = kind else { unreachable!() };
    let voxel = (*voxel_size).clamp(0.01, 10.0);
    if !size.is_finite() || *size <= 0.0 {
        return Err(format!("[CHECK] VolumeCube size must be positive (got {size})"));
    }
    let half = size * 0.5;
    let origin = Vec3::new(center[0] - half, center[1] - half, center[2] - half);
    let n = ((size / voxel).ceil() as usize).clamp(1, 64);
    let dims = [n, n, n];
    let density = vec![*value; dims[0] * dims[1] * dims[2]];
    Ok(GeoValue::Volume(VolumeGrid::new(origin, voxel, dims, density)?))
}

pub(super) fn eval_sdf_grid_boolean(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::SdfGridBoolean { a, b, op } = kind else { unreachable!() };
    let va = graph.eval_node(a, external, visiting, cache)?;
    let vb = graph.eval_node(b, external, visiting, cache)?;
    let combine = |x: f32, y: f32| match op.as_str() {
        "union" | "min" => x.min(y),
        "intersect" | "intersection" | "max" => x.max(y),
        "difference" | "sub" => x.max(-y),
        _ => x.min(y),
    };
    if let (GeoValue::SparseVolume(sa), GeoValue::SparseVolume(sb)) = (&va, &vb) {
        if (sa.voxel_size - sb.voxel_size).abs() <= 1e-9 && (sa.origin - sb.origin).len() <= 1e-9 {
            let bg = combine(sa.background, sb.background);
            let mut out = SparseVolumeGrid::new(sa.origin, sa.voxel_size, bg)?;
            let mut keys: BTreeSet<(i32, i32, i32)> = sa.bricks.keys().copied().collect();
            keys.extend(sb.bricks.keys().copied());
            for key in keys {
                let mut brick = vec![bg; SparseVolumeGrid::BRICK_CELLS];
                let ba = sa.bricks.get(&key);
                let bb = sb.bricks.get(&key);
                for idx in 0..SparseVolumeGrid::BRICK_CELLS {
                    let x = ba.map(|v| v[idx]).unwrap_or(sa.background);
                    let y = bb.map(|v| v[idx]).unwrap_or(sb.background);
                    brick[idx] = combine(x, y);
                }
                out.bricks.insert(key, brick);
            }
            out.prune(1e-6);
            return Ok(GeoValue::SparseVolume(out));
        }
    }
    let ga = match va {
        GeoValue::Volume(g) => g,
        GeoValue::SparseVolume(sg) => sg.to_dense()?,
        _ => return Err(format!("[CHECK] SdfGridBoolean '{node_id}' expected Volume input")),
    };
    let gb = match vb {
        GeoValue::Volume(g) => g,
        GeoValue::SparseVolume(sg) => sg.to_dense()?,
        _ => return Err(format!("[CHECK] SdfGridBoolean '{node_id}' expected Volume input")),
    };
    if ga.dims != gb.dims {
        return Err(format!(
            "[CHECK] SdfGridBoolean '{node_id}': grid dims mismatch {:?} vs {:?}",
            ga.dims, gb.dims
        ));
    }
    let out: Vec<f32> = ga
        .density
        .iter()
        .zip(gb.density.iter())
        .map(|(&x, &y)| combine(x, y))
        .collect();
    volume_out(&ga, out)
}

pub(super) fn eval_sdf_offset(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::SdfOffset { volume, offset } = kind else { unreachable!() };
    let off = *offset as f32;
    match graph.eval_node(volume, external, visiting, cache)? {
        GeoValue::SparseVolume(mut sg) => {
            sg.background += off;
            for brick in sg.bricks.values_mut() {
                for v in brick.iter_mut() {
                    *v += off;
                }
            }
            Ok(GeoValue::SparseVolume(sg))
        }
        GeoValue::Volume(g) => {
            let out: Vec<f32> = g.density.iter().map(|v| v + off).collect();
            volume_out(&g, out)
        }
        _ => Err(format!("[CHECK] SdfOffset '{node_id}' expected Volume or SparseVolume input")),
    }
}

pub(super) fn eval_sdf_fillet(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::SdfFillet { volume, radius } = kind else { unreachable!() };
    let mut g = require_volume(graph, volume, node_id, "SdfFillet", external, visiting, cache)?;
    // Fillet approximation: blur passes ~ radius/voxel (documented).
    let passes = ((radius / g.voxel_size.max(1e-9)).ceil() as usize).clamp(1, 8);
    for _ in 0..passes {
        g = convolve_3x3x3(&g, false)?;
    }
    Ok(GeoValue::Volume(g))
}

pub(super) fn eval_sdf_mean_curvature(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::SdfMeanCurvature { volume } = kind else { unreachable!() };
    let g = require_volume(graph, volume, node_id, "SdfMeanCurvature", external, visiting, cache)?;
    let [nx, ny, nz] = g.dims;
    let h = g.voxel_size as f32;
    // Mean curvature via gradient-of-normal divergence:
    // grad phi at cell centers (central differences), normalized,
    // then divergence of the unit-normal field.
    let grad_at = |x: usize, y: usize, z: usize| -> (f32, f32, f32) {
        let (xi, yi, zi) = (x as isize, y as isize, z as isize);
        let gx = (at_clamped(&g, xi + 1, yi, zi) - at_clamped(&g, xi - 1, yi, zi)) / (2.0 * h);
        let gy = (at_clamped(&g, xi, yi + 1, zi) - at_clamped(&g, xi, yi - 1, zi)) / (2.0 * h);
        let gz = (at_clamped(&g, xi, yi, zi + 1) - at_clamped(&g, xi, yi, zi - 1)) / (2.0 * h);
        (gx, gy, gz)
    };
    let normal_at = |x: usize, y: usize, z: usize| -> (f32, f32, f32) {
        let (gx, gy, gz) = grad_at(x, y, z);
        let l = (gx * gx + gy * gy + gz * gz).sqrt().max(1e-12);
        (gx / l, gy / l, gz / l)
    };
    let mut out = vec![0.0f32; g.density.len()];
    for z in 0..nz {
        for y in 0..ny {
            for x in 0..nx {
                let (xi, yi, zi) = (x as isize, y as isize, z as isize);
                let clamp_idx = |v: isize, hi: usize| v.clamp(0, hi as isize - 1) as usize;
                let (x0, x1) = (clamp_idx(xi - 1, nx), clamp_idx(xi + 1, nx));
                let (y0, y1) = (clamp_idx(yi - 1, ny), clamp_idx(yi + 1, ny));
                let (z0, z1) = (clamp_idx(zi - 1, nz), clamp_idx(zi + 1, nz));
                let dnx = (normal_at(x1, y, z).0 - normal_at(x0, y, z).0) / (2.0 * h);
                let dny = (normal_at(x, y1, z).1 - normal_at(x, y0, z).1) / (2.0 * h);
                let dnz = (normal_at(x, y, z1).2 - normal_at(x, y, z0).2) / (2.0 * h);
                out[grid_idx(g.dims, x, y, z)] = dnx + dny + dnz;
            }
        }
    }
    volume_out(&g, out)
}

pub(super) fn eval_sdf_mean(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::SdfMean { volume, iterations } = kind else { unreachable!() };
    let mut g = require_volume(graph, volume, node_id, "SdfMean", external, visiting, cache)?;
    for _ in 0..(*iterations).clamp(1, 16) {
        g = convolve_3x3x3(&g, false)?;
    }
    Ok(GeoValue::Volume(g))
}

pub(super) fn eval_sdf_median(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::SdfMedian { volume } = kind else { unreachable!() };
    let g = require_volume(graph, volume, node_id, "SdfMedian", external, visiting, cache)?;
    Ok(GeoValue::Volume(convolve_3x3x3(&g, true)?))
}

pub(super) fn eval_sdf_laplacian(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::SdfLaplacian { volume } = kind else { unreachable!() };
    let g = require_volume(graph, volume, node_id, "SdfLaplacian", external, visiting, cache)?;
    let [nx, ny, nz] = g.dims;
    let h2 = (g.voxel_size * g.voxel_size) as f32;
    let mut out = vec![0.0f32; g.density.len()];
    for z in 0..nz {
        for y in 0..ny {
            for x in 0..nx {
                let (xi, yi, zi) = (x as isize, y as isize, z as isize);
                let c = at_clamped(&g, xi, yi, zi);
                let s = at_clamped(&g, xi + 1, yi, zi)
                    + at_clamped(&g, xi - 1, yi, zi)
                    + at_clamped(&g, xi, yi + 1, zi)
                    + at_clamped(&g, xi, yi - 1, zi)
                    + at_clamped(&g, xi, yi, zi + 1)
                    + at_clamped(&g, xi, yi, zi - 1);
                out[grid_idx(g.dims, x, y, z)] = (s - 6.0 * c) / h2.max(1e-12);
            }
        }
    }
    volume_out(&g, out)
}

pub(super) fn eval_field_to_grid(
    _graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    _external: &BTreeMap<String, PolyMesh>,
    _visiting: &mut BTreeSet<String>,
    _cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::FieldToGrid { field, voxel_size, bounds_min, bounds_max } = kind else { unreachable!() };
    let voxel = (*voxel_size).clamp(0.01, 10.0);
    let dims = grid_dims_for_bounds(*bounds_min, *bounds_max, voxel);
    let total = dims[0] * dims[1] * dims[2];
    let origin = Vec3::new(bounds_min[0], bounds_min[1], bounds_min[2]);
    let time = super::field::scene_time_scope();
    let mut density = Vec::with_capacity(total);
    for iz in 0..dims[2] {
        for iy in 0..dims[1] {
            for ix in 0..dims[0] {
                let p = Vec3::new(
                    bounds_min[0] + (ix as f64 + 0.5) * voxel,
                    bounds_min[1] + (iy as f64 + 0.5) * voxel,
                    bounds_min[2] + (iz as f64 + 0.5) * voxel,
                );
                let idx = ix + dims[0] * (iy + dims[1] * iz);
                let ctx = super::field::FieldContext {
                    index: idx,
                    count: total,
                    pos: p,
                    scene_time_s: time,
                    ..Default::default()
                };
                density.push(field.eval(&ctx) as f32);
            }
        }
    }
    let _ = node_id;
    Ok(GeoValue::Volume(VolumeGrid::new(origin, voxel, dims, density)?))
}

fn points_of(
    graph: &GeometryNodeGraph,
    input: &str,
    node_id: &str,
    op: &str,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<Vec<PointSample>, String> {
    match graph.eval_node(input, external, visiting, cache)? {
        GeoValue::Points(p) => Ok(p),
        _ => Err(format!("[CHECK] {op} '{node_id}' expected Points input")),
    }
}

pub(super) fn eval_points_to_sdf_grid(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::PointsToSdfGrid { points, voxel_size, bounds_min, bounds_max } = kind else { unreachable!() };
    let samples = points_of(graph, points, node_id, "PointsToSdfGrid", external, visiting, cache)?;
    if samples.is_empty() {
        return Err("[CHECK] PointsToSdfGrid needs at least one point".into());
    }
    let voxel = (*voxel_size).clamp(0.01, 10.0);
    let dims = grid_dims_for_bounds(*bounds_min, *bounds_max, voxel);
    let origin = Vec3::new(bounds_min[0], bounds_min[1], bounds_min[2]);
    // Unsigned distance to the nearest sample point (surface through samples).
    let mut density = Vec::with_capacity(dims[0] * dims[1] * dims[2]);
    for iz in 0..dims[2] {
        for iy in 0..dims[1] {
            for ix in 0..dims[0] {
                let p = Vec3::new(
                    bounds_min[0] + (ix as f64 + 0.5) * voxel,
                    bounds_min[1] + (iy as f64 + 0.5) * voxel,
                    bounds_min[2] + (iz as f64 + 0.5) * voxel,
                );
                let mut best = f64::INFINITY;
                for s in &samples {
                    best = best.min((p - s.pos).len());
                }
                density.push(best as f32);
            }
        }
    }
    Ok(GeoValue::Volume(VolumeGrid::new(origin, voxel, dims, density)?))
}

pub(super) fn eval_grid_sample_index(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::GridSampleIndex { volume, index } = kind else { unreachable!() };
    match graph.eval_node(volume, external, visiting, cache)? {
        GeoValue::SparseVolume(sg) => {
            Ok(GeoValue::Float(sg.get_voxel(index[0] as i32, index[1] as i32, index[2] as i32) as f64))
        }
        GeoValue::Volume(g) => {
            let (x, y, z) = (index[0], index[1], index[2]);
            if x < 0 || y < 0 || z < 0 || x >= g.dims[0] as i64 || y >= g.dims[1] as i64 || z >= g.dims[2] as i64 {
                return Err(format!(
                    "[CHECK] GridSampleIndex '{node_id}': index {index:?} out of range {:?}",
                    g.dims
                ));
            }
            Ok(GeoValue::Float(g.density[grid_idx(g.dims, x as usize, y as usize, z as usize)] as f64))
        }
        _ => Err(format!("[CHECK] GridSampleIndex '{node_id}' expected Volume or SparseVolume input")),
    }
}

pub(super) fn eval_grid_set_background(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::GridSetBackground { volume, background } = kind else { unreachable!() };
    match graph.eval_node(volume, external, visiting, cache)? {
        GeoValue::SparseVolume(mut sg) => {
            let old_bg = sg.background;
            sg.background = *background;
            for brick in sg.bricks.values_mut() {
                for v in brick.iter_mut() {
                    if (*v - old_bg).abs() <= 1e-12 {
                        *v = *background;
                    }
                }
            }
            Ok(GeoValue::SparseVolume(sg))
        }
        GeoValue::Volume(g) => {
            let out: Vec<f32> = g.density.iter().map(|v| if *v == 0.0 { *background } else { *v }).collect();
            volume_out(&g, out)
        }
        _ => Err(format!("[CHECK] GridSetBackground '{node_id}' expected Volume or SparseVolume input")),
    }
}

pub(super) fn eval_grid_set_transform(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::GridSetTransform { volume, translate } = kind else { unreachable!() };
    let shift = Vec3::new(translate[0], translate[1], translate[2]);
    match graph.eval_node(volume, external, visiting, cache)? {
        GeoValue::SparseVolume(mut sg) => {
            sg.origin = sg.origin + shift;
            Ok(GeoValue::SparseVolume(sg))
        }
        GeoValue::Volume(mut g) => {
            g.origin = g.origin + shift;
            Ok(GeoValue::Volume(g))
        }
        _ => Err(format!("[CHECK] GridSetTransform '{node_id}' expected Volume or SparseVolume input")),
    }
}

pub(super) fn eval_rasterize_points(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::RasterizePoints { points, voxel_size, radius, bounds_min, bounds_max } = kind else { unreachable!() };
    let samples = points_of(graph, points, node_id, "RasterizePoints", external, visiting, cache)?;
    if samples.is_empty() {
        return Err("[CHECK] RasterizePoints needs at least one point".into());
    }
    let voxel = (*voxel_size).clamp(0.01, 10.0);
    let dims = grid_dims_for_bounds(*bounds_min, *bounds_max, voxel);
    let origin = Vec3::new(bounds_min[0], bounds_min[1], bounds_min[2]);
    let r = (*radius).max(0.0);
    let mut density = vec![0.0f32; dims[0] * dims[1] * dims[2]];
    for iz in 0..dims[2] {
        for iy in 0..dims[1] {
            for ix in 0..dims[0] {
                let p = Vec3::new(
                    bounds_min[0] + (ix as f64 + 0.5) * voxel,
                    bounds_min[1] + (iy as f64 + 0.5) * voxel,
                    bounds_min[2] + (iz as f64 + 0.5) * voxel,
                );
                let inside = samples.iter().any(|s| (p - s.pos).len() <= r);
                if inside {
                    density[grid_idx(dims, ix, iy, iz)] = 1.0;
                }
            }
        }
    }
    Ok(GeoValue::Volume(VolumeGrid::new(origin, voxel, dims, density)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bump_grid() -> VolumeGrid {
        // 24^3 grid, voxel 0.5 (domain 12^3), Gaussian bump sigma=1 at center.
        let dims = [24usize, 24, 24];
        let mut density = vec![0.0f32; dims[0] * dims[1] * dims[2]];
        for z in 0..dims[2] {
            for y in 0..dims[1] {
                for x in 0..dims[0] {
                    let p = Vec3::new(
                        (x as f64 + 0.5) * 0.5 - 6.0,
                        (y as f64 + 0.5) * 0.5 - 6.0,
                        (z as f64 + 0.5) * 0.5 - 6.0,
                    );
                    density[grid_idx(dims, x, y, z)] =
                        (-p.len_sq() / 2.0).exp() as f32;
                }
            }
        }
        VolumeGrid::new(Vec3::new(-6.0, -6.0, -6.0), 0.5, dims, density).unwrap()
    }

    fn peak_and_argmax(g: &VolumeGrid) -> (f32, [usize; 3]) {
        let mut best = f32::NEG_INFINITY;
        let mut at = [0usize; 3];
        for z in 0..g.dims[2] {
            for y in 0..g.dims[1] {
                for x in 0..g.dims[0] {
                    let v = g.density[grid_idx(g.dims, x, y, z)];
                    if v > best {
                        best = v;
                        at = [x, y, z];
                    }
                }
            }
        }
        (best, at)
    }

    #[test]
    fn grid_advect_maccormack_moves_bump_and_retains_peak() {
        // Audit B6: 20 half-voxel steps (+X) = 10 voxels of travel.
        // MacCormack must move the peak by ~+10 x-voxels while retaining
        // far more amplitude than single-backtrace semi-Lagrangian.
        let mut g = bump_grid();
        let (peak0, at0) = peak_and_argmax(&g);
        assert!(peak0 > 0.9, "initial bump peak {peak0}");
        // Plain SL baseline for comparison (one Euler backtrace per step).
        let mut sl = g.clone();
        for _ in 0..20 {
            let mut next = vec![0.0f32; sl.density.len()];
            for z in 0..sl.dims[2] {
                for y in 0..sl.dims[1] {
                    for x in 0..sl.dims[0] {
                        next[grid_idx(sl.dims, x, y, z)] =
                            sl.sample(voxel_pos(&sl, x, y, z) - Vec3::new(0.25, 0.0, 0.0));
                    }
                }
            }
            sl = VolumeGrid::new(sl.origin, sl.voxel_size, sl.dims, next).unwrap();
        }
        for _ in 0..20 {
            g = advect_maccormack(&g, Vec3::new(0.5, 0.0, 0.0), 0.5).unwrap();
        }
        let (peak_mc, at_mc) = peak_and_argmax(&g);
        let (peak_sl, at_sl) = peak_and_argmax(&sl);
        assert_eq!(at_mc[0], at0[0] + 10, "MacCormack peak should move +10 voxels: {at0:?} -> {at_mc:?}");
        assert_eq!(at_sl[0], at0[0] + 10, "SL peak should also move +10: {at_sl:?}");
        assert!(
            peak_mc > peak_sl * 1.15,
            "MacCormack must retain peak better than Euler SL: mc={peak_mc} sl={peak_sl}"
        );
        assert!(peak_mc > 0.55, "MacCormack peak retention: {peak_mc}");
        // No overshoot beyond the original maximum (limiter contract).
        assert!(g.density.iter().all(|v| *v <= peak0 + 1e-6), "no new maxima");
    }

    #[test]
    fn sparse_grid_advect_maccormack_runs_without_densification_at_large_coords() {
        // Place a bump at voxel x=5000 (far outside dense 128^3 cap) and advect +4 voxels along +X.
        let mut sg = SparseVolumeGrid::new(Vec3::ZERO, 1.0, 0.0).unwrap();
        for dz in -1..=1 {
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let r2 = (dx * dx + dy * dy + dz * dz) as f32;
                    let v = (-0.5 * r2).exp();
                    sg.set_voxel(5000 + dx, 100 + dy, -200 + dz, v).unwrap();
                }
            }
        }
        // Dense conversion would fail (span or offset exceeds dense grid semantics); sparse advection succeeds directly.
        let adv = advect_sparse_maccormack(&sg, Vec3::new(4.0, 0.0, 0.0), 1.0).unwrap();
        assert!(adv.brick_count() <= 8, "stays sparse: {} bricks", adv.brick_count());
        let peak = adv.get_voxel(5004, 100, -200);
        assert!((peak - 1.0).abs() < 1e-5, "exact integer shift must preserve peak=1.0, got {peak}");
        assert!(adv.get_voxel(5000, 100, -200).abs() < 1e-5, "old center cleared");
    }
}
