use super::*;

pub(crate) fn eval_grid_mean(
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
    match eval_vol_or_sparse(graph, volume, node_id, "GridMean", external, visiting, cache)? {
        GeoValue::SparseVolume(mut sg) => {
            for _ in 0..(*iterations).clamp(1, 16) {
                sg = sparse_convolve_3x3x3(&sg, false)?;
            }
            Ok(GeoValue::SparseVolume(sg))
        }
        GeoValue::Volume(mut g) => {
            for _ in 0..(*iterations).clamp(1, 16) {
                g = convolve_3x3x3(&g, false)?;
            }
            Ok(GeoValue::Volume(g))
        }
        _ => unreachable!(),
    }
}

pub(crate) fn eval_grid_median(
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
    match eval_vol_or_sparse(graph, volume, node_id, "GridMedian", external, visiting, cache)? {
        GeoValue::SparseVolume(sg) => Ok(GeoValue::SparseVolume(sparse_convolve_3x3x3(&sg, true)?)),
        GeoValue::Volume(g) => Ok(GeoValue::Volume(convolve_3x3x3(&g, true)?)),
        _ => unreachable!(),
    }
}

pub(crate) fn eval_grid_poisson(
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
    match eval_vol_or_sparse(graph, rhs, node_id, "GridPoisson", external, visiting, cache)? {
        GeoValue::SparseVolume(sr) => {
            let h2 = (sr.voxel_size * sr.voxel_size) as f32;
            let mut u = SparseVolumeGrid::new(sr.origin, sr.voxel_size, 0.0)?;
            for _ in 0..(*iterations).clamp(1, 256) {
                let mut active = SparseVolumeGrid::new(sr.origin, sr.voxel_size, 0.0)?;
                for &k in sr.bricks.keys().chain(u.bricks.keys()) {
                    active.bricks.entry(k).or_insert_with(|| vec![0.0; SparseVolumeGrid::BRICK_CELLS]);
                }
                let next = sparse_stencil_bricks(&active, 1, 0.0, |_, ix, iy, iz| {
                    let sum6 = u.get_voxel(ix + 1, iy, iz)
                        + u.get_voxel(ix - 1, iy, iz)
                        + u.get_voxel(ix, iy + 1, iz)
                        + u.get_voxel(ix, iy - 1, iz)
                        + u.get_voxel(ix, iy, iz + 1)
                        + u.get_voxel(ix, iy, iz - 1);
                    (sum6 - h2 * sr.get_voxel(ix, iy, iz)) / 6.0
                })?;
                u = next;
            }
            Ok(GeoValue::SparseVolume(u))
        }
        GeoValue::Volume(r) => {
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
        _ => unreachable!(),
    }
}

pub(crate) fn eval_grid_prune(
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

pub(crate) fn eval_grid_dilate(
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
    match eval_vol_or_sparse(graph, volume, node_id, "GridDilate", external, visiting, cache)? {
        GeoValue::SparseVolume(sg) => Ok(GeoValue::SparseVolume(sparse_morph_6nbr(&sg, true, *iterations)?)),
        GeoValue::Volume(g) => Ok(GeoValue::Volume(morph_6nbr(&g, true, *iterations)?)),
        _ => unreachable!(),
    }
}

pub(crate) fn eval_grid_erode(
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
    match eval_vol_or_sparse(graph, volume, node_id, "GridErode", external, visiting, cache)? {
        GeoValue::SparseVolume(sg) => Ok(GeoValue::SparseVolume(sparse_morph_6nbr(&sg, false, *iterations)?)),
        GeoValue::Volume(g) => Ok(GeoValue::Volume(morph_6nbr(&g, false, *iterations)?)),
        _ => unreachable!(),
    }
}

pub(crate) fn eval_grid_topology_boolean(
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
    let mode = op.to_ascii_lowercase();
    if !matches!(mode.as_str(), "union" | "intersect" | "difference" | "diff" | "sub") {
        return Err(format!(
            "[CHECK] GridTopologyBoolean '{node_id}': unknown op '{op}' (use union|intersect|difference)"
        ));
    }
    let va = eval_vol_or_sparse(graph, a, node_id, "GridTopologyBoolean", external, visiting, cache)?;
    let vb = eval_vol_or_sparse(graph, b, node_id, "GridTopologyBoolean", external, visiting, cache)?;
    if matches!((&va, &vb), (GeoValue::SparseVolume(_), _) | (_, GeoValue::SparseVolume(_))) {
        let sa = coerce_sparse_ref(&va)?;
        let sb = coerce_sparse_ref(&vb)?;
        let signed_sdf = sa.background < 0.0
            || sb.background < 0.0
            || sa.bricks.values().any(|br| br.iter().any(|&v| v < 0.0))
            || sb.bricks.values().any(|br| br.iter().any(|&v| v < 0.0));
        let combine = |x: f32, y: f32| {
            if signed_sdf {
                match mode.as_str() {
                    "union" => x.min(y),
                    "intersect" => x.max(y),
                    _ => x.max(-y),
                }
            } else {
                match mode.as_str() {
                    "union" => x.max(y),
                    "intersect" => x.min(y),
                    _ => (x - y).max(0.0),
                }
            }
        };
        let bg = combine(sa.background, sb.background);
        return Ok(GeoValue::SparseVolume(sparse_binary_in_a_space(&sa, &sb, bg, combine)?));
    }
    let (GeoValue::Volume(ga), GeoValue::Volume(gb)) = (va, vb) else { unreachable!() };
    let signed_sdf = ga.density.iter().any(|&v| v < 0.0) || gb.density.iter().any(|&v| v < 0.0);
    let [nx, ny, nz] = ga.dims;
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
                        _ => va.max(-vb),
                    }
                } else {
                    match mode.as_str() {
                        "union" => va.max(vb),
                        "intersect" => va.min(vb),
                        _ => (va - vb).max(0.0),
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

pub(crate) fn eval_grid_sample(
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

pub(crate) fn eval_grid_voxel_info(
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

pub(crate) fn eval_grid_resample(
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
    let new_vs = (*voxel_size).clamp(0.005, 10.0);
    match eval_vol_or_sparse(graph, volume, node_id, "GridResample", external, visiting, cache)? {
        GeoValue::SparseVolume(sg) => {
            let mut out = SparseVolumeGrid::new(sg.origin, new_vs, sg.background)?;
            let mut dst_bricks: BTreeSet<(i32, i32, i32)> = BTreeSet::new();
            for &(bx, by, bz) in sg.bricks.keys() {
                let bmin = sparse_voxel_pos(&sg, bx * 8 - 1, by * 8 - 1, bz * 8 - 1);
                let bmax = sparse_voxel_pos(&sg, bx * 8 + 8, by * 8 + 8, bz * 8 + 8);
                let x0 = (((bmin.x - sg.origin.x) / new_vs).floor() as i32).div_euclid(8);
                let y0 = (((bmin.y - sg.origin.y) / new_vs).floor() as i32).div_euclid(8);
                let z0 = (((bmin.z - sg.origin.z) / new_vs).floor() as i32).div_euclid(8);
                let x1 = (((bmax.x - sg.origin.x) / new_vs).ceil() as i32).div_euclid(8);
                let y1 = (((bmax.y - sg.origin.y) / new_vs).ceil() as i32).div_euclid(8);
                let z1 = (((bmax.z - sg.origin.z) / new_vs).ceil() as i32).div_euclid(8);
                for dz in z0..=z1 {
                    for dy in y0..=y1 {
                        for dx in x0..=x1 {
                            dst_bricks.insert((dx, dy, dz));
                        }
                    }
                }
            }
            for (bx, by, bz) in dst_bricks {
                let mut brick = vec![sg.background; SparseVolumeGrid::BRICK_CELLS];
                let mut any = false;
                for lz in 0..8 {
                    let iz = bz * 8 + lz;
                    for ly in 0..8 {
                        let iy = by * 8 + ly;
                        for lx in 0..8 {
                            let ix = bx * 8 + lx;
                            let v = sg.sample(sparse_voxel_pos(&out, ix, iy, iz));
                            brick[(lx + 8 * (ly + 8 * lz)) as usize] = v;
                            if (v - sg.background).abs() > 1e-7 {
                                any = true;
                            }
                        }
                    }
                }
                if any {
                    out.bricks.insert((bx, by, bz), brick);
                }
            }
            Ok(GeoValue::SparseVolume(out))
        }
        GeoValue::Volume(g) => {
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
        _ => unreachable!(),
    }
}

pub(crate) fn eval_grid_math(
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
    let mode = op.to_ascii_lowercase();
    if !matches!(mode.as_str(), "add" | "sub" | "mul" | "max" | "min" | "invert") {
        return Err(format!(
            "[CHECK] GridMath '{node_id}': unknown op '{op}' (use add|sub|mul|max|min|invert)"
        ));
    }
    let va = eval_vol_or_sparse(graph, a, node_id, "GridMath", external, visiting, cache)?;
    let vb = match b {
        Some(bid) => Some(eval_vol_or_sparse(graph, bid, node_id, "GridMath", external, visiting, cache)?),
        None => None,
    };
    let apply_op = |x: f32, y: f32| match mode.as_str() {
        "add" => x + y,
        "sub" => x - y,
        "mul" => x * y,
        "max" => x.max(y),
        "min" => x.min(y),
        _ => 1.0 - x,
    };
    if matches!((&va, &vb), (GeoValue::SparseVolume(_), _) | (_, Some(GeoValue::SparseVolume(_)))) {
        let sa = coerce_sparse_ref(&va)?;
        return match vb {
            None => {
                let bg = apply_op(sa.background, *scalar);
                Ok(GeoValue::SparseVolume(sparse_map_voxels(&sa, bg, |x| apply_op(x, *scalar))?))
            }
            Some(vb_val) => {
                let sb = coerce_sparse_ref(&vb_val)?;
                let bg = apply_op(sa.background, sb.background);
                Ok(GeoValue::SparseVolume(sparse_binary_in_a_space(&sa, &sb, bg, apply_op)?))
            }
        };
    }
    let GeoValue::Volume(ga) = va else { unreachable!() };
    let gb = vb.map(|v| match v {
        GeoValue::Volume(g) => g,
        _ => unreachable!(),
    });
    let [nx, ny, nz] = ga.dims;
    let mut out = vec![0.0f32; ga.density.len()];
    for z in 0..nz {
        for y in 0..ny {
            for x in 0..nx {
                let va = ga.density[grid_idx(ga.dims, x, y, z)];
                let vb = match &gb {
                    Some(bg) => bg.sample(voxel_pos(&ga, x, y, z)),
                    None => *scalar,
                };
                out[grid_idx(ga.dims, x, y, z)] = apply_op(va, vb);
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

pub(crate) fn eval_sdf_box_volume(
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



fn volume_out(g: &VolumeGrid, density: Vec<f32>) -> Result<GeoValue, String> {
    Ok(GeoValue::Volume(VolumeGrid::new(g.origin, g.voxel_size, g.dims, density)?))
}

fn grid_dims_for_bounds(min: [f64; 3], max: [f64; 3], voxel: f64) -> [usize; 3] {
    [
        (((max[0] - min[0]) / voxel).ceil() as usize).clamp(1, 256),
        (((max[1] - min[1]) / voxel).ceil() as usize).clamp(1, 256),
        (((max[2] - min[2]) / voxel).ceil() as usize).clamp(1, 256),
    ]
}

pub(crate) fn eval_grid_deactivate(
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

pub(crate) fn eval_grid_to_points(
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

pub(crate) fn eval_volume_cube(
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

pub(crate) fn eval_sdf_grid_boolean(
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
    if matches!((&va, &vb), (GeoValue::SparseVolume(_), _) | (_, GeoValue::SparseVolume(_))) {
        let sa = coerce_sparse_ref(&va).map_err(|_| format!("[CHECK] SdfGridBoolean '{node_id}' expected Volume input"))?;
        let sb = coerce_sparse_ref(&vb).map_err(|_| format!("[CHECK] SdfGridBoolean '{node_id}' expected Volume input"))?;
        let bg = combine(sa.background, sb.background);
        let mut out = sparse_binary_in_a_space(&sa, &sb, bg, combine)?;
        out.prune(1e-6);
        return Ok(GeoValue::SparseVolume(out));
    }
    let ga = match va {
        GeoValue::Volume(g) => g,
        _ => return Err(format!("[CHECK] SdfGridBoolean '{node_id}' expected Volume input")),
    };
    let gb = match vb {
        GeoValue::Volume(g) => g,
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

pub(crate) fn eval_sdf_offset(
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

pub(crate) fn eval_sdf_fillet(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::SdfFillet { volume, radius } = kind else { unreachable!() };
    let val = eval_vol_or_sparse(graph, volume, node_id, "SdfFillet", external, visiting, cache)?;
    let r = *radius as f32;
    if r <= 0.0 {
        return Ok(val);
    }
    match val {
        GeoValue::SparseVolume(mut sg) => {
            let h = (sg.voxel_size as f32).max(1e-5);
            let total_t = 0.5 * r * r;
            let max_dt = 0.12 * h * h;
            let passes = ((total_t / max_dt).ceil() as usize).clamp(1, 24);
            let dt = (total_t / passes as f32).min(max_dt);
            let max_k = 2.0 / h;
            let grad_of = |g: &SparseVolumeGrid, ix: i32, iy: i32, iz: i32| -> (f32, f32, f32) {
                (
                    (g.get_voxel(ix + 1, iy, iz) - g.get_voxel(ix - 1, iy, iz)) / (2.0 * h),
                    (g.get_voxel(ix, iy + 1, iz) - g.get_voxel(ix, iy - 1, iz)) / (2.0 * h),
                    (g.get_voxel(ix, iy, iz + 1) - g.get_voxel(ix, iy, iz - 1)) / (2.0 * h),
                )
            };
            let norm_of = |g: &SparseVolumeGrid, ix: i32, iy: i32, iz: i32| -> (f32, f32, f32, f32) {
                let (gx, gy, gz) = grad_of(g, ix, iy, iz);
                let l = (gx * gx + gy * gy + gz * gz).sqrt();
                if l <= 1e-8 { (0.0, 0.0, 0.0, 0.0) } else { (gx / l, gy / l, gz / l, l) }
            };
            for _ in 0..passes {
                sg = sparse_stencil_bricks(&sg, 2, sg.background, |g, ix, iy, iz| {
                    let c = g.get_voxel(ix, iy, iz);
                    let (_, _, _, gm) = norm_of(g, ix, iy, iz);
                    if gm <= 1e-8 {
                        return c;
                    }
                    let dnx = (norm_of(g, ix + 1, iy, iz).0 - norm_of(g, ix - 1, iy, iz).0) / (2.0 * h);
                    let dny = (norm_of(g, ix, iy + 1, iz).1 - norm_of(g, ix, iy - 1, iz).1) / (2.0 * h);
                    let dnz = (norm_of(g, ix, iy, iz + 1).2 - norm_of(g, ix, iy, iz - 1).2) / (2.0 * h);
                    let kappa = (dnx + dny + dnz).clamp(-max_k, max_k);
                    c + dt * kappa * gm
                })?;
            }
            Ok(GeoValue::SparseVolume(sg))
        }
        GeoValue::Volume(mut g) => {
            let [nx, ny, nz] = g.dims;
            let h = (g.voxel_size as f32).max(1e-5);
            let total_t = 0.5 * r * r;
            let max_dt = 0.12 * h * h;
            let passes = ((total_t / max_dt).ceil() as usize).clamp(1, 24);
            let dt = (total_t / passes as f32).min(max_dt);
            let max_k = 2.0 / h;
            let clamp_i = |v: isize, hi: usize| v.clamp(0, hi as isize - 1) as usize;
            let norm_at = |grid: &VolumeGrid, xi: isize, yi: isize, zi: isize| -> (f32, f32, f32, f32) {
                let gx = (at_clamped(grid, xi + 1, yi, zi) - at_clamped(grid, xi - 1, yi, zi)) / (2.0 * h);
                let gy = (at_clamped(grid, xi, yi + 1, zi) - at_clamped(grid, xi, yi - 1, zi)) / (2.0 * h);
                let gz = (at_clamped(grid, xi, yi, zi + 1) - at_clamped(grid, xi, yi, zi - 1)) / (2.0 * h);
                let l = (gx * gx + gy * gy + gz * gz).sqrt();
                if l <= 1e-8 { (0.0, 0.0, 0.0, 0.0) } else { (gx / l, gy / l, gz / l, l) }
            };
            for _ in 0..passes {
                let mut next = vec![0.0f32; g.density.len()];
                for z in 0..nz {
                    for y in 0..ny {
                        for x in 0..nx {
                            let (xi, yi, zi) = (x as isize, y as isize, z as isize);
                            let idx = grid_idx(g.dims, x, y, z);
                            let c = g.density[idx];
                            let (_, _, _, gm) = norm_at(&g, xi, yi, zi);
                            if gm <= 1e-8 {
                                next[idx] = c;
                                continue;
                            }
                            let x0 = clamp_i(xi - 1, nx) as isize;
                            let x1 = clamp_i(xi + 1, nx) as isize;
                            let y0 = clamp_i(yi - 1, ny) as isize;
                            let y1 = clamp_i(yi + 1, ny) as isize;
                            let z0 = clamp_i(zi - 1, nz) as isize;
                            let z1 = clamp_i(zi + 1, nz) as isize;
                            let dnx = (norm_at(&g, x1, yi, zi).0 - norm_at(&g, x0, yi, zi).0) / (2.0 * h);
                            let dny = (norm_at(&g, xi, y1, zi).1 - norm_at(&g, xi, y0, zi).1) / (2.0 * h);
                            let dnz = (norm_at(&g, xi, yi, z1).2 - norm_at(&g, xi, yi, z0).2) / (2.0 * h);
                            let kappa = (dnx + dny + dnz).clamp(-max_k, max_k);
                            next[idx] = c + dt * kappa * gm;
                        }
                    }
                }
                g = match volume_out(&g, next)? {
                    GeoValue::Volume(vg) => vg,
                    _ => unreachable!(),
                };
            }
            Ok(GeoValue::Volume(g))
        }
        _ => unreachable!(),
    }
}

pub(crate) fn eval_sdf_mean_curvature(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::SdfMeanCurvature { volume } = kind else { unreachable!() };
    match eval_vol_or_sparse(graph, volume, node_id, "SdfMeanCurvature", external, visiting, cache)? {
        GeoValue::SparseVolume(sg) => {
            let h = sg.voxel_size as f32;
            let nrm = |g: &SparseVolumeGrid, ix: i32, iy: i32, iz: i32| -> (f32, f32, f32) {
                let gx = (g.get_voxel(ix + 1, iy, iz) - g.get_voxel(ix - 1, iy, iz)) / (2.0 * h);
                let gy = (g.get_voxel(ix, iy + 1, iz) - g.get_voxel(ix, iy - 1, iz)) / (2.0 * h);
                let gz = (g.get_voxel(ix, iy, iz + 1) - g.get_voxel(ix, iy, iz - 1)) / (2.0 * h);
                let l = (gx * gx + gy * gy + gz * gz).sqrt().max(1e-12);
                (gx / l, gy / l, gz / l)
            };
            let out = sparse_stencil_bricks(&sg, 2, 0.0, |g, ix, iy, iz| {
                let dnx = (nrm(g, ix + 1, iy, iz).0 - nrm(g, ix - 1, iy, iz).0) / (2.0 * h);
                let dny = (nrm(g, ix, iy + 1, iz).1 - nrm(g, ix, iy - 1, iz).1) / (2.0 * h);
                let dnz = (nrm(g, ix, iy, iz + 1).2 - nrm(g, ix, iy, iz - 1).2) / (2.0 * h);
                dnx + dny + dnz
            })?;
            Ok(GeoValue::SparseVolume(out))
        }
        GeoValue::Volume(g) => {
            let [nx, ny, nz] = g.dims;
            let h = g.voxel_size as f32;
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
        _ => unreachable!(),
    }
}

pub(crate) fn eval_sdf_mean(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::SdfMean { volume, iterations } = kind else { unreachable!() };
    match eval_vol_or_sparse(graph, volume, node_id, "SdfMean", external, visiting, cache)? {
        GeoValue::SparseVolume(mut sg) => {
            for _ in 0..(*iterations).clamp(1, 16) {
                sg = sparse_convolve_3x3x3(&sg, false)?;
            }
            Ok(GeoValue::SparseVolume(sg))
        }
        GeoValue::Volume(mut g) => {
            for _ in 0..(*iterations).clamp(1, 16) {
                g = convolve_3x3x3(&g, false)?;
            }
            Ok(GeoValue::Volume(g))
        }
        _ => unreachable!(),
    }
}

pub(crate) fn eval_sdf_median(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::SdfMedian { volume } = kind else { unreachable!() };
    match eval_vol_or_sparse(graph, volume, node_id, "SdfMedian", external, visiting, cache)? {
        GeoValue::SparseVolume(sg) => Ok(GeoValue::SparseVolume(sparse_convolve_3x3x3(&sg, true)?)),
        GeoValue::Volume(g) => Ok(GeoValue::Volume(convolve_3x3x3(&g, true)?)),
        _ => unreachable!(),
    }
}

pub(crate) fn eval_sdf_laplacian(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::SdfLaplacian { volume } = kind else { unreachable!() };
    match eval_vol_or_sparse(graph, volume, node_id, "SdfLaplacian", external, visiting, cache)? {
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
        _ => unreachable!(),
    }
}

pub(crate) fn eval_field_to_grid(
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

pub(crate) fn eval_points_to_sdf_grid(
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

pub(crate) fn eval_grid_sample_index(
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

pub(crate) fn eval_grid_set_background(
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

pub(crate) fn eval_grid_set_transform(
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

pub(crate) fn eval_rasterize_points(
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


