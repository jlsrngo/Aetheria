use super::*;

fn bump_grid() -> VolumeGrid {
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
    let mut g = bump_grid();
    let (peak0, at0) = peak_and_argmax(&g);
    assert!(peak0 > 0.9, "initial bump peak {peak0}");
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
    assert!(g.density.iter().all(|v| *v <= peak0 + 1e-6), "no new maxima");
}

#[test]
fn sparse_grid_advect_maccormack_runs_without_densification_at_large_coords() {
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
    let adv = advect_sparse_maccormack(&sg, Vec3::new(4.0, 0.0, 0.0), 1.0).unwrap();
    assert!(adv.brick_count() <= 8, "stays sparse: {} bricks", adv.brick_count());
    let peak = adv.get_voxel(5004, 100, -200);
    assert!((peak - 1.0).abs() < 1e-5, "exact integer shift must preserve peak=1.0, got {peak}");
    assert!(adv.get_voxel(5000, 100, -200).abs() < 1e-5, "old center cleared");
}

#[test]
fn sparse_native_volume_and_sdf_nodes_avoid_dense_clamp_everywhere() {
    let mut sa = SparseVolumeGrid::new(Vec3::ZERO, 0.5, 10.0).unwrap();
    let mut sb = SparseVolumeGrid::new(Vec3::new(0.25, 0.0, 0.0), 0.5, 10.0).unwrap();
    for gz in -3..=3 {
        for gy in -3..=3 {
            for gx in -3..=3 {
                let da = ((gx * gx + gy * gy + gz * gz) as f64).sqrt() * 0.5 - 1.0;
                sa.set_voxel(gx + 8, gy + 8, gz + 8, da as f32).unwrap();
                sb.set_voxel(gx + 8000, gy + 8, gz + 8, da as f32).unwrap();
            }
        }
    }
    let u = sparse_binary_in_a_space(&sa, &sb, 10.0, f32::min).unwrap();
    assert!(u.bricks.len() >= 2 && u.bricks.len() <= 32, "union remains sparse: {}", u.bricks.len());
    assert!(u.get_voxel(8, 8, 8) < 0.0, "first sphere interior preserved");
    assert!(u.sample(Vec3::new(4000.5, 4.25, 4.25)) < 0.0, "second sphere interior at x=4000.5 preserved");

    let g_grad = sparse_stencil_bricks(&sa, 1, 0.0, |gr, ix, iy, iz| {
        0.5 * (gr.get_voxel(ix + 1, iy, iz) - gr.get_voxel(ix - 1, iy, iz)) / (gr.voxel_size as f32)
    })
    .unwrap();
    assert!(g_grad.get_voxel(10, 8, 8) > 0.5, "sparse SDF gradient along +X");

    let smoothed = sparse_convolve_3x3x3(&sa, false).unwrap();
    assert!(smoothed.bricks.len() <= 27);
    let morphed = sparse_morph_6nbr(&sa, true, 1).unwrap();
    assert!(morphed.bricks.len() <= 27);

    let graph = GeometryNodeGraph {
        nodes: BTreeMap::new(),
        output_node: "mesh_out".into(),
    };
    let ext = BTreeMap::new();
    let mut c = BTreeMap::new();
    c.insert("in_sg".to_string(), GeoValue::SparseVolume(u));
    let kind = GeoNodeKind::VolumeToMesh { volume: "in_sg".into(), threshold: 0.0 };
    let mut visiting = BTreeSet::new();
    let out = eval_volume_to_mesh(&graph, "mesh_out", &kind, &ext, &mut visiting, &mut c).unwrap();
    let GeoValue::Mesh(mesh) = out else { panic!("expected mesh") };
    assert!(!mesh.faces.is_empty(), "sparse VolumeToMesh must extract both far-apart spheres");
    assert!(mesh.verts.iter().any(|p| p.x < 10.0), "extracted first sphere near x=4");
    assert!(mesh.verts.iter().any(|p| p.x > 3995.0), "extracted second sphere near x=4000");

    let run_sp = |k: GeoNodeKind, inp: SparseVolumeGrid| -> SparseVolumeGrid {
        let mut cm = BTreeMap::new();
        cm.insert("v".to_string(), GeoValue::SparseVolume(inp.clone()));
        cm.insert("v2".to_string(), GeoValue::SparseVolume(inp));
        let mut vis = BTreeSet::new();
        let res = match &k {
            GeoNodeKind::GridClip { .. } => eval_grid_clip(&graph, "n", &k, &ext, &mut vis, &mut cm),
            GeoNodeKind::GridCurl { .. } => eval_grid_curl(&graph, "n", &k, &ext, &mut vis, &mut cm),
            GeoNodeKind::GridDivergence { .. } => eval_grid_divergence(&graph, "n", &k, &ext, &mut vis, &mut cm),
            GeoNodeKind::GridGradient { .. } => eval_grid_gradient(&graph, "n", &k, &ext, &mut vis, &mut cm),
            GeoNodeKind::GridLaplacian { .. } => eval_grid_laplacian(&graph, "n", &k, &ext, &mut vis, &mut cm),
            GeoNodeKind::GridMean { .. } => eval_grid_mean(&graph, "n", &k, &ext, &mut vis, &mut cm),
            GeoNodeKind::GridMedian { .. } => eval_grid_median(&graph, "n", &k, &ext, &mut vis, &mut cm),
            GeoNodeKind::GridPoisson { .. } => eval_grid_poisson(&graph, "n", &k, &ext, &mut vis, &mut cm),
            GeoNodeKind::GridDilate { .. } => eval_grid_dilate(&graph, "n", &k, &ext, &mut vis, &mut cm),
            GeoNodeKind::GridErode { .. } => eval_grid_erode(&graph, "n", &k, &ext, &mut vis, &mut cm),
            GeoNodeKind::GridTopologyBoolean { .. } => eval_grid_topology_boolean(&graph, "n", &k, &ext, &mut vis, &mut cm),
            GeoNodeKind::GridResample { .. } => eval_grid_resample(&graph, "n", &k, &ext, &mut vis, &mut cm),
            GeoNodeKind::GridMath { .. } => eval_grid_math(&graph, "n", &k, &ext, &mut vis, &mut cm),
            GeoNodeKind::SdfFillet { .. } => eval_sdf_fillet(&graph, "n", &k, &ext, &mut vis, &mut cm),
            GeoNodeKind::SdfMeanCurvature { .. } => eval_sdf_mean_curvature(&graph, "n", &k, &ext, &mut vis, &mut cm),
            GeoNodeKind::SdfMean { .. } => eval_sdf_mean(&graph, "n", &k, &ext, &mut vis, &mut cm),
            GeoNodeKind::SdfMedian { .. } => eval_sdf_median(&graph, "n", &k, &ext, &mut vis, &mut cm),
            GeoNodeKind::SdfLaplacian { .. } => eval_sdf_laplacian(&graph, "n", &k, &ext, &mut vis, &mut cm),
            _ => unreachable!(),
        }.unwrap();
        match res {
            GeoValue::SparseVolume(sg) => sg,
            other => panic!("expected SparseVolume, got {:?}", std::mem::discriminant(&other)),
        }
    };
    for kind in [
        GeoNodeKind::GridClip { volume: "v".into(), min: -0.5, max: 2.0 },
        GeoNodeKind::GridCurl { vx: "v".into(), vy: "v".into(), vz: "v".into() },
        GeoNodeKind::GridDivergence { vx: "v".into(), vy: "v".into(), vz: "v".into() },
        GeoNodeKind::GridGradient { volume: "v".into(), axis: "magnitude".into() },
        GeoNodeKind::GridLaplacian { volume: "v".into() },
        GeoNodeKind::GridMean { volume: "v".into(), iterations: 1 },
        GeoNodeKind::GridMedian { volume: "v".into() },
        GeoNodeKind::GridPoisson { rhs: "v".into(), iterations: 2 },
        GeoNodeKind::GridDilate { volume: "v".into(), iterations: 1 },
        GeoNodeKind::GridErode { volume: "v".into(), iterations: 1 },
        GeoNodeKind::GridTopologyBoolean { a: "v".into(), b: "v2".into(), op: "union".into() },
        GeoNodeKind::GridResample { volume: "v".into(), voxel_size: 1.0 },
        GeoNodeKind::GridMath { a: "v".into(), b: Some("v2".into()), op: "add".into(), scalar: 1.0 },
        GeoNodeKind::SdfFillet { volume: "v".into(), radius: 0.5 },
        GeoNodeKind::SdfMeanCurvature { volume: "v".into() },
        GeoNodeKind::SdfMean { volume: "v".into(), iterations: 1 },
        GeoNodeKind::SdfMedian { volume: "v".into() },
        GeoNodeKind::SdfLaplacian { volume: "v".into() },
    ] {
        let sp = run_sp(kind, sa.clone());
        assert!(sp.brick_count() >= 1);
    }
}
