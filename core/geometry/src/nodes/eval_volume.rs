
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
                    (((max.x - min.x) / voxel).ceil() as usize).clamp(1, 256),
                    (((max.y - min.y) / voxel).ceil() as usize).clamp(1, 256),
                    (((max.z - min.z) / voxel).ceil() as usize).clamp(1, 256),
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
    let thr = *threshold;
    match graph.eval_node(volume, external, visiting, cache)? {
        GeoValue::SparseVolume(sg) => {
            if sg.bricks.is_empty() {
                return Ok(GeoValue::Mesh(PolyMesh::new()));
            }
            let mut remaining: BTreeSet<(i32, i32, i32)> = sg.bricks.keys().copied().collect();
            let mut merged = PolyMesh::new();
            let mut q = std::collections::VecDeque::new();
            while let Some(seed) = remaining.pop_first() {
                let (mut bmin, mut bmax) = (seed, seed);
                q.push_back(seed);
                while let Some((bx, by, bz)) = q.pop_front() {
                    bmin = (bmin.0.min(bx), bmin.1.min(by), bmin.2.min(bz));
                    bmax = (bmax.0.max(bx), bmax.1.max(by), bmax.2.max(bz));
                    for dz in -1..=1 {
                        for dy in -1..=1 {
                            for dx in -1..=1 {
                                let nb = (bx + dx, by + dy, bz + dz);
                                if remaining.remove(&nb) {
                                    q.push_back(nb);
                                }
                            }
                        }
                    }
                }
                let pad = 1.0 * sg.voxel_size;
                let min_corner = Vec3::new(
                    sg.origin.x + (bmin.0 * SparseVolumeGrid::BRICK_DIM) as f64 * sg.voxel_size - pad,
                    sg.origin.y + (bmin.1 * SparseVolumeGrid::BRICK_DIM) as f64 * sg.voxel_size - pad,
                    sg.origin.z + (bmin.2 * SparseVolumeGrid::BRICK_DIM) as f64 * sg.voxel_size - pad,
                );
                let max_corner = Vec3::new(
                    sg.origin.x + ((bmax.0 + 1) * SparseVolumeGrid::BRICK_DIM) as f64 * sg.voxel_size + pad,
                    sg.origin.y + ((bmax.1 + 1) * SparseVolumeGrid::BRICK_DIM) as f64 * sg.voxel_size + pad,
                    sg.origin.z + ((bmax.2 + 1) * SparseVolumeGrid::BRICK_DIM) as f64 * sg.voxel_size + pad,
                );
                let sg_ref = sg.clone();
                let part = crate::core::sdf::extract_sdf_field(
                    min_corner,
                    max_corner,
                    sg.voxel_size,
                    move |p| thr - sg_ref.sample(p) as f64,
                    1,
                    1,
                )?;
                let base_v = merged.verts.len();
                merged.verts.extend_from_slice(&part.verts);
                for mut f in part.faces {
                    for vi in f.verts.iter_mut() {
                        *vi += base_v;
                    }
                    merged.faces.push(f);
                }
            }
            Ok(GeoValue::Mesh(merged))
        }
        GeoValue::Volume(grid) => {
            let max_corner = Vec3::new(
                grid.origin.x + grid.dims[0] as f64 * grid.voxel_size,
                grid.origin.y + grid.dims[1] as f64 * grid.voxel_size,
                grid.origin.z + grid.dims[2] as f64 * grid.voxel_size,
            );
            let sample_grid = grid.clone();
            Ok(GeoValue::Mesh(crate::core::sdf::extract_sdf_field(
                grid.origin,
                max_corner,
                grid.voxel_size,
                move |p| thr - sample_grid.sample(p) as f64,
                1,
                1,
            )?))
        }
        _ => Err(format!("[CHECK] VolumeToMesh '{node_id}' expected Volume input")),
    }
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

fn sparse_brick_halo<'a, I>(keys: I, radius: i32) -> BTreeSet<(i32, i32, i32)>
where
    I: IntoIterator<Item = &'a (i32, i32, i32)>,
{
    let mut set = BTreeSet::new();
    for &(bx, by, bz) in keys {
        for dz in -radius..=radius {
            for dy in -radius..=radius {
                for dx in -radius..=radius {
                    set.insert((bx + dx, by + dy, bz + dz));
                }
            }
        }
    }
    set
}

fn sparse_map_voxels(
    sg: &SparseVolumeGrid,
    bg_out: f32,
    op: impl Fn(f32) -> f32,
) -> Result<SparseVolumeGrid, String> {
    let mut out = SparseVolumeGrid::new(sg.origin, sg.voxel_size, bg_out)?;
    for (&key, brick) in &sg.bricks {
        let mut nb = vec![bg_out; SparseVolumeGrid::BRICK_CELLS];
        for (i, &v) in brick.iter().enumerate() {
            nb[i] = op(v);
        }
        out.bricks.insert(key, nb);
    }
    out.prune(1e-7);
    Ok(out)
}

fn sparse_stencil_bricks<F>(
    sg: &SparseVolumeGrid,
    halo: i32,
    bg_out: f32,
    stencil: F,
) -> Result<SparseVolumeGrid, String>
where
    F: Fn(&SparseVolumeGrid, i32, i32, i32) -> f32,
{
    let mut out = SparseVolumeGrid::new(sg.origin, sg.voxel_size, bg_out)?;
    let keys = sparse_brick_halo(sg.bricks.keys(), halo);
    for (bx, by, bz) in keys {
        let mut brick = vec![bg_out; SparseVolumeGrid::BRICK_CELLS];
        let mut any = false;
        for lz in 0..8 {
            let iz = bz * 8 + lz;
            for ly in 0..8 {
                let iy = by * 8 + ly;
                for lx in 0..8 {
                    let ix = bx * 8 + lx;
                    let v = stencil(sg, ix, iy, iz);
                    brick[(lx + 8 * (ly + 8 * lz)) as usize] = v;
                    if (v - bg_out).abs() > 1e-7 {
                        any = true;
                    }
                }
            }
        }
        if any {
            out.bricks.insert((bx, by, bz), brick);
        }
    }
    Ok(out)
}

fn sparse_convolve_3x3x3(sg: &SparseVolumeGrid, median: bool) -> Result<SparseVolumeGrid, String> {
    sparse_stencil_bricks(sg, 1, sg.background, |g, ix, iy, iz| {
        let mut vals = [0.0f32; 27];
        let mut k = 0usize;
        let mut sum = 0.0f32;
        for dz in -1..=1 {
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let v = g.get_voxel(ix + dx, iy + dy, iz + dz);
                    vals[k] = v;
                    sum += v;
                    k += 1;
                }
            }
        }
        if median {
            vals.sort_by(|a, b| a.total_cmp(b));
            vals[13]
        } else {
            sum / 27.0
        }
    })
}

fn sparse_morph_6nbr(
    sg: &SparseVolumeGrid,
    dilate: bool,
    iterations: usize,
) -> Result<SparseVolumeGrid, String> {
    let mut cur = sg.clone();
    for _ in 0..iterations.clamp(1, 16) {
        cur = sparse_stencil_bricks(&cur, 1, cur.background, |g, ix, iy, iz| {
            let ns = [
                g.get_voxel(ix, iy, iz),
                g.get_voxel(ix + 1, iy, iz),
                g.get_voxel(ix - 1, iy, iz),
                g.get_voxel(ix, iy + 1, iz),
                g.get_voxel(ix, iy - 1, iz),
                g.get_voxel(ix, iy, iz + 1),
                g.get_voxel(ix, iy, iz - 1),
            ];
            if dilate {
                ns.into_iter().fold(f32::NEG_INFINITY, f32::max)
            } else {
                ns.into_iter().fold(f32::INFINITY, f32::min)
            }
        })?;
    }
    Ok(cur)
}

fn eval_vol_or_sparse(
    graph: &GeometryNodeGraph,
    input: &str,
    node_id: &str,
    op_name: &str,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    match graph.eval_node(input, external, visiting, cache)? {
        v @ (GeoValue::Volume(_) | GeoValue::SparseVolume(_)) => Ok(v),
        _ => Err(format!(
            "[CHECK] {op_name} '{node_id}' expected Volume or SparseVolume input"
        )),
    }
}

fn coerce_sparse_ref(v: &GeoValue) -> Result<SparseVolumeGrid, String> {
    match v {
        GeoValue::SparseVolume(sg) => Ok(sg.clone()),
        GeoValue::Volume(g) => SparseVolumeGrid::from_dense(g, 0.0),
        _ => Err("[CHECK] expected volume".into()),
    }
}

fn sparse_binary_in_a_space(
    sa: &SparseVolumeGrid,
    sb: &SparseVolumeGrid,
    bg_out: f32,
    op: impl Fn(f32, f32) -> f32,
) -> Result<SparseVolumeGrid, String> {
    let mut out = SparseVolumeGrid::new(sa.origin, sa.voxel_size, bg_out)?;
    let mut keys: BTreeSet<(i32, i32, i32)> = sa.bricks.keys().copied().collect();
    for &(bx, by, bz) in sb.bricks.keys() {
        let bmin = sparse_voxel_pos(sb, bx * 8, by * 8, bz * 8);
        let bmax = sparse_voxel_pos(sb, bx * 8 + 7, by * 8 + 7, bz * 8 + 7);
        let ix0 = (((bmin.x - sa.origin.x) / sa.voxel_size).floor() as i32).div_euclid(8) - 1;
        let iy0 = (((bmin.y - sa.origin.y) / sa.voxel_size).floor() as i32).div_euclid(8) - 1;
        let iz0 = (((bmin.z - sa.origin.z) / sa.voxel_size).floor() as i32).div_euclid(8) - 1;
        let ix1 = (((bmax.x - sa.origin.x) / sa.voxel_size).ceil() as i32).div_euclid(8) + 1;
        let iy1 = (((bmax.y - sa.origin.y) / sa.voxel_size).ceil() as i32).div_euclid(8) + 1;
        let iz1 = (((bmax.z - sa.origin.z) / sa.voxel_size).ceil() as i32).div_euclid(8) + 1;
        for kz in iz0..=iz1 {
            for ky in iy0..=iy1 {
                for kx in ix0..=ix1 {
                    keys.insert((kx, ky, kz));
                }
            }
        }
    }
    let aligned = (sa.voxel_size - sb.voxel_size).abs() <= 1e-9
        && (sa.origin - sb.origin).len() <= 1e-9;
    for (bx, by, bz) in keys {
        let mut brick = vec![bg_out; SparseVolumeGrid::BRICK_CELLS];
        let mut any = false;
        let ba = sa.bricks.get(&(bx, by, bz));
        let bb = if aligned { sb.bricks.get(&(bx, by, bz)) } else { None };
        for lz in 0..8 {
            let iz = bz * 8 + lz;
            for ly in 0..8 {
                let iy = by * 8 + ly;
                for lx in 0..8 {
                    let ix = bx * 8 + lx;
                    let idx = (lx + 8 * (ly + 8 * lz)) as usize;
                    let va = ba.map(|b| b[idx]).unwrap_or(sa.background);
                    let vb = if aligned {
                        bb.map(|b| b[idx]).unwrap_or(sb.background)
                    } else {
                        sb.sample(sparse_voxel_pos(sa, ix, iy, iz))
                    };
                    let v = op(va, vb);
                    brick[idx] = v;
                    if (v - bg_out).abs() > 1e-7 {
                        any = true;
                    }
                }
            }
        }
        if any {
            out.bricks.insert((bx, by, bz), brick);
        }
    }
    Ok(out)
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
    let (lo, hi) = (min.min(*max), min.max(*max));
    match eval_vol_or_sparse(graph, volume, node_id, "GridClip", external, visiting, cache)? {
        GeoValue::SparseVolume(sg) => {
            let bg = sg.background.clamp(lo, hi);
            Ok(GeoValue::SparseVolume(sparse_map_voxels(&sg, bg, |v| v.clamp(lo, hi))?))
        }
        GeoValue::Volume(g) => {
            let out: Vec<f32> = g.density.iter().map(|v| v.clamp(lo, hi)).collect();
            Ok(GeoValue::Volume(VolumeGrid::new(
                g.origin,
                g.voxel_size,
                g.dims,
                out,
            )?))
        }
        _ => unreachable!(),
    }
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
    let ex = eval_vol_or_sparse(graph, vx, node_id, "GridCurl", external, visiting, cache)?;
    let ey = eval_vol_or_sparse(graph, vy, node_id, "GridCurl", external, visiting, cache)?;
    let ez = eval_vol_or_sparse(graph, vz, node_id, "GridCurl", external, visiting, cache)?;
    if matches!((&ex, &ey, &ez), (GeoValue::SparseVolume(_), _, _) | (_, GeoValue::SparseVolume(_), _) | (_, _, GeoValue::SparseVolume(_))) {
        let sx = coerce_sparse_ref(&ex)?;
        let sy = coerce_sparse_ref(&ey)?;
        let sz = coerce_sparse_ref(&ez)?;
        let inv2h = 0.5 / (sx.voxel_size as f32).max(1e-6);
        let dx_s = Vec3::new(sx.voxel_size, 0.0, 0.0);
        let dy_s = Vec3::new(0.0, sx.voxel_size, 0.0);
        let dz_s = Vec3::new(0.0, 0.0, sx.voxel_size);
        let mut union_seed = SparseVolumeGrid::new(sx.origin, sx.voxel_size, 0.0)?;
        for &k in sx.bricks.keys().chain(sy.bricks.keys()).chain(sz.bricks.keys()) {
            union_seed.bricks.entry(k).or_insert_with(|| vec![0.0; SparseVolumeGrid::BRICK_CELLS]);
        }
        let out = sparse_stencil_bricks(&union_seed, 1, 0.0, |_, ix, iy, iz| {
            let p = sparse_voxel_pos(&sx, ix, iy, iz);
            let dw_dy = (sz.sample(p + dy_s) - sz.sample(p - dy_s)) * inv2h;
            let dv_dz = (sy.sample(p + dz_s) - sy.sample(p - dz_s)) * inv2h;
            let du_dz = (sx.sample(p + dz_s) - sx.sample(p - dz_s)) * inv2h;
            let dw_dx = (sz.sample(p + dx_s) - sz.sample(p - dx_s)) * inv2h;
            let dv_dx = (sy.sample(p + dx_s) - sy.sample(p - dx_s)) * inv2h;
            let du_dy = (sx.sample(p + dy_s) - sx.sample(p - dy_s)) * inv2h;
            let cx = dw_dy - dv_dz;
            let cy = du_dz - dw_dx;
            let cz = dv_dx - du_dy;
            (cx * cx + cy * cy + cz * cz).sqrt()
        })?;
        return Ok(GeoValue::SparseVolume(out));
    }
    let (GeoValue::Volume(gx), GeoValue::Volume(gy), GeoValue::Volume(gz)) = (ex, ey, ez) else { unreachable!() };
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
    let ex = eval_vol_or_sparse(graph, vx, node_id, "GridDivergence", external, visiting, cache)?;
    let ey = eval_vol_or_sparse(graph, vy, node_id, "GridDivergence", external, visiting, cache)?;
    let ez = eval_vol_or_sparse(graph, vz, node_id, "GridDivergence", external, visiting, cache)?;
    if matches!((&ex, &ey, &ez), (GeoValue::SparseVolume(_), _, _) | (_, GeoValue::SparseVolume(_), _) | (_, _, GeoValue::SparseVolume(_))) {
        let sx = coerce_sparse_ref(&ex)?;
        let sy = coerce_sparse_ref(&ey)?;
        let sz = coerce_sparse_ref(&ez)?;
        let inv2h = 0.5 / (sx.voxel_size as f32).max(1e-6);
        let dx_s = Vec3::new(sx.voxel_size, 0.0, 0.0);
        let dy_s = Vec3::new(0.0, sx.voxel_size, 0.0);
        let dz_s = Vec3::new(0.0, 0.0, sx.voxel_size);
        let mut union_seed = SparseVolumeGrid::new(sx.origin, sx.voxel_size, 0.0)?;
        for &k in sx.bricks.keys().chain(sy.bricks.keys()).chain(sz.bricks.keys()) {
            union_seed.bricks.entry(k).or_insert_with(|| vec![0.0; SparseVolumeGrid::BRICK_CELLS]);
        }
        let out = sparse_stencil_bricks(&union_seed, 1, 0.0, |_, ix, iy, iz| {
            let p = sparse_voxel_pos(&sx, ix, iy, iz);
            let du_dx = (sx.sample(p + dx_s) - sx.sample(p - dx_s)) * inv2h;
            let dv_dy = (sy.sample(p + dy_s) - sy.sample(p - dy_s)) * inv2h;
            let dw_dz = (sz.sample(p + dz_s) - sz.sample(p - dz_s)) * inv2h;
            du_dx + dv_dy + dw_dz
        })?;
        return Ok(GeoValue::SparseVolume(out));
    }
    let (GeoValue::Volume(gx), GeoValue::Volume(gy), GeoValue::Volume(gz)) = (ex, ey, ez) else { unreachable!() };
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
    let mode = axis.to_ascii_lowercase();
    let axis_id = match mode.as_str() {
        "x" => 0,
        "y" => 1,
        "z" => 2,
        "magnitude" | "mag" | "length" => 3,
        _ => {
            return Err(format!(
                "[CHECK] GridGradient '{node_id}': unknown axis '{axis}' (use x|y|z|magnitude)"
            ));
        }
    };
    match eval_vol_or_sparse(graph, volume, node_id, "GridGradient", external, visiting, cache)? {
        GeoValue::SparseVolume(sg) => {
            let inv2h = 0.5 / (sg.voxel_size as f32).max(1e-6);
            let out = sparse_stencil_bricks(&sg, 1, 0.0, |g, ix, iy, iz| {
                let gx = (g.get_voxel(ix + 1, iy, iz) - g.get_voxel(ix - 1, iy, iz)) * inv2h;
                let gy = (g.get_voxel(ix, iy + 1, iz) - g.get_voxel(ix, iy - 1, iz)) * inv2h;
                let gz = (g.get_voxel(ix, iy, iz + 1) - g.get_voxel(ix, iy, iz - 1)) * inv2h;
                match axis_id {
                    0 => gx,
                    1 => gy,
                    2 => gz,
                    _ => (gx * gx + gy * gy + gz * gz).sqrt(),
                }
            })?;
            Ok(GeoValue::SparseVolume(out))
        }
        GeoValue::Volume(g) => {
            let [nx, ny, nz] = g.dims;
            let inv2h = 0.5 / (g.voxel_size as f32).max(1e-6);
            let mut out = vec![0.0f32; g.density.len()];
            for z in 0..nz {
                for y in 0..ny {
                    for x in 0..nx {
                        let (xi, yi, zi) = (x as isize, y as isize, z as isize);
                        let gx = (at_clamped(&g, xi + 1, yi, zi) - at_clamped(&g, xi - 1, yi, zi)) * inv2h;
                        let gy = (at_clamped(&g, xi, yi + 1, zi) - at_clamped(&g, xi, yi - 1, zi)) * inv2h;
                        let gz = (at_clamped(&g, xi, yi, zi + 1) - at_clamped(&g, xi, yi, zi - 1)) * inv2h;
                        out[grid_idx(g.dims, x, y, z)] = match axis_id {
                            0 => gx,
                            1 => gy,
                            2 => gz,
                            _ => (gx * gx + gy * gy + gz * gz).sqrt(),
                        };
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
        _ => unreachable!(),
    }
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
    match eval_vol_or_sparse(graph, volume, node_id, "GridLaplacian", external, visiting, cache)? {
        GeoValue::SparseVolume(sg) => {
            let h2 = ((sg.voxel_size * sg.voxel_size) as f32).max(1e-12);
            let out = sparse_stencil_bricks(&sg, 1, 0.0, |g, ix, iy, iz| {
                let c = g.get_voxel(ix, iy, iz);
                let s = g.get_voxel(ix + 1, iy, iz)
                    + g.get_voxel(ix - 1, iy, iz)
                    + g.get_voxel(ix, iy + 1, iz)
                    + g.get_voxel(ix, iy - 1, iz)
                    + g.get_voxel(ix, iy, iz + 1)
                    + g.get_voxel(ix, iy, iz - 1);
                (s - 6.0 * c) / h2
            })?;
            Ok(GeoValue::SparseVolume(out))
        }
        GeoValue::Volume(g) => {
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
        _ => unreachable!(),
    }
}

#[path = "eval_volume_ops.rs"]
mod eval_volume_ops;
pub(crate) use self::eval_volume_ops::*;

#[cfg(test)]
#[path = "eval_volume_tests.rs"]
mod tests;
