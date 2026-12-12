use super::super::*;
use crate::core::model::geometry_set::VolumeGrid;
use crate::core::PolyMesh;
use std::collections::{BTreeMap, BTreeSet};

fn eval(g: &GeometryNodeGraph, id: &str) -> GeoValue {
    g.eval_node(id, &BTreeMap::new(), &mut BTreeSet::new(), &mut BTreeMap::new())
        .unwrap()
}

fn volume_of(v: GeoValue) -> VolumeGrid {
    match v {
        GeoValue::Volume(g) => g,
        other => panic!("expected Volume, got {:?}", std::mem::discriminant(&other)),
    }
}

fn graph(nodes: Vec<(&str, GeoNodeKind)>, output: &str) -> GeometryNodeGraph {
    GeometryNodeGraph {
        nodes: nodes.into_iter().map(|(k, v)| (k.to_string(), v)).collect(),
        output_node: output.to_string(),
    }
}

fn cube_grid() -> (GeometryNodeGraph, &'static str) {
    let g = graph(
        vec![(
            "vol",
            GeoNodeKind::VolumeCube { center: [0.0; 3], size: 2.0, voxel_size: 0.5, value: 1.0 },
        )],
        "vol",
    );
    (g, "vol")
}

#[test]
fn kmot_sim17_volume_cube_deactivate_background_transform() {
    let (base, _) = cube_grid();
    let mut nodes = base.nodes.clone();
    nodes.insert(
        "deact".into(),
        GeoNodeKind::GridDeactivate { volume: "vol".into(), threshold: 2.0 },
    );
    nodes.insert(
        "bg".into(),
        GeoNodeKind::GridSetBackground { volume: "deact".into(), background: -1.0 },
    );
    nodes.insert(
        "moved".into(),
        GeoNodeKind::GridSetTransform { volume: "bg".into(), translate: [3.0, 0.0, 0.0] },
    );
    nodes.insert(
        "pts".into(),
        GeoNodeKind::GridToPoints { volume: "vol".into(), threshold: 0.5 },
    );
    nodes.insert(
        "idx".into(),
        GeoNodeKind::GridSampleIndex { volume: "vol".into(), index: [1, 1, 1] },
    );
    let g = GeometryNodeGraph { nodes, output_node: "moved".into() };
    let vol = volume_of(eval(&g, "vol"));
    assert_eq!(vol.dims, [4, 4, 4]);
    assert!(vol.density.iter().all(|v| *v == 1.0));
    // Deactivate with threshold above all values zeroes everything.
    let deact = volume_of(eval(&g, "deact"));
    assert!(deact.density.iter().all(|v| *v == 0.0));
    // Background fills the zeroed cells.
    let bg = volume_of(eval(&g, "bg"));
    assert!(bg.density.iter().all(|v| *v == -1.0));
    // Transform shifts origin only.
    let moved = volume_of(eval(&g, "moved"));
    assert!((moved.origin.x - vol.origin.x - 3.0).abs() < 1e-12);
    assert_eq!(moved.density, bg.density);
    // GridToPoints: one point per active cell.
    match eval(&g, "pts") {
        GeoValue::Points(p) => assert_eq!(p.len(), 64),
        other => panic!("expected Points, got {:?}", std::mem::discriminant(&other)),
    }
    // SampleIndex reads the filled value; out-of-range errors.
    match eval(&g, "idx") {
        GeoValue::Float(f) => assert_eq!(f, 1.0),
        other => panic!("expected Float, got {:?}", std::mem::discriminant(&other)),
    }
    let mut bad = graph(
        vec![
            ("vol", GeoNodeKind::VolumeCube { center: [0.0; 3], size: 1.0, voxel_size: 0.5, value: 1.0 }),
            ("idx", GeoNodeKind::GridSampleIndex { volume: "vol".into(), index: [9, 0, 0] }),
        ],
        "idx",
    );
    assert!(bad.evaluate_mesh(&BTreeMap::new()).is_err());
    let _ = &mut bad;
}

#[test]
fn kmot_sim17_sdf_ops_boolean_offset_fillet_curvature() {
    let mut nodes = BTreeMap::new();
    nodes.insert("a".into(), GeoNodeKind::SdfSphereVolume {
        center: [0.0; 3],
        radius: 1.0,
        voxel_size: 0.25,
        padding: 0.5,
    });
    nodes.insert("b".into(), GeoNodeKind::SdfSphereVolume {
        center: [1.0, 0.0, 0.0],
        radius: 1.0,
        voxel_size: 0.25,
        padding: 0.5,
    });
    nodes.insert("uni".into(), GeoNodeKind::SdfGridBoolean { a: "a".into(), b: "b".into(), op: "union".into() });
    nodes.insert("inter".into(), GeoNodeKind::SdfGridBoolean { a: "a".into(), b: "b".into(), op: "intersect".into() });
    nodes.insert("off".into(), GeoNodeKind::SdfOffset { volume: "a".into(), offset: 0.5 });
    nodes.insert("fil".into(), GeoNodeKind::SdfFillet { volume: "a".into(), radius: 0.25 });
    nodes.insert("mean".into(), GeoNodeKind::SdfMean { volume: "a".into(), iterations: 1 });
    nodes.insert("med".into(), GeoNodeKind::SdfMedian { volume: "a".into() });
    nodes.insert("lap".into(), GeoNodeKind::SdfLaplacian { volume: "a".into() });
    nodes.insert("curv".into(), GeoNodeKind::SdfMeanCurvature { volume: "a".into() });
    let g = GeometryNodeGraph { nodes, output_node: "uni".into() };
    let a = volume_of(eval(&g, "a"));
    assert_eq!(a.dims, volume_of(eval(&g, "b")).dims);
    let uni = volume_of(eval(&g, "uni"));
    let inter = volume_of(eval(&g, "inter"));
    for i in 0..a.density.len() {
        assert!((uni.density[i] - a.density[i].min(volume_of(eval(&g, "b")).density[i])).abs() < 1e-6);
        assert!(inter.density[i] >= uni.density[i] - 1e-6, "intersect >= union for SDF");
    }
    let off = volume_of(eval(&g, "off"));
    for i in 0..a.density.len() {
        assert!((off.density[i] - a.density[i] - 0.5).abs() < 1e-6);
    }
    // Fillet/mean/median smooth: variance not larger than the raw sphere SDF.
    let var = |d: &[f32]| -> f64 {
        let m = d.iter().sum::<f32>() / d.len() as f32;
        d.iter().map(|v| (*v as f64 - m as f64).powi(2)).sum::<f64>() / d.len() as f64
    };
    let v0 = var(&a.density);
    assert!(var(&volume_of(eval(&g, "fil")).density) <= v0 + 1e-9);
    assert!(var(&volume_of(eval(&g, "mean")).density) <= v0 + 1e-9);
    let _ = var(&volume_of(eval(&g, "med")).density);
    // Laplacian of a linear-ish SDF region is near zero at the center cell-ish; just finite.
    assert!(volume_of(eval(&g, "lap")).density.iter().all(|v| v.is_finite()));
    // Mean curvature of a sphere is ~ -2/r (sign per our convention) — finite, mostly negative inside band.
    let curv = volume_of(eval(&g, "curv"));
    assert!(curv.density.iter().all(|v| v.is_finite()));
    let neg_frac = curv.density.iter().filter(|v| **v < 0.0).count() as f64 / curv.density.len() as f64;
    assert!(neg_frac > 0.3, "sphere mean curvature mostly negative: {neg_frac}");
    // Mismatched dims rejected.
    let mut bad_nodes = BTreeMap::new();
    bad_nodes.insert("a".into(), GeoNodeKind::VolumeCube { center: [0.0; 3], size: 1.0, voxel_size: 0.5, value: 1.0 });
    bad_nodes.insert("b".into(), GeoNodeKind::VolumeCube { center: [0.0; 3], size: 2.0, voxel_size: 0.5, value: 1.0 });
    bad_nodes.insert("u".into(), GeoNodeKind::SdfGridBoolean { a: "a".into(), b: "b".into(), op: "union".into() });
    let gb = GeometryNodeGraph { nodes: bad_nodes, output_node: "u".into() };
    assert!(gb.evaluate_mesh(&BTreeMap::new()).unwrap_err().contains("[CHECK]"));
    let _ = PolyMesh::new();
}

#[test]
fn kmot_sim17_field_to_grid_points_sdf_and_rasterize() {
    // FieldToGrid with PosX field over [-1,1]^3 at voxel 0.5.
    let g = graph(
        vec![(
            "vol",
            GeoNodeKind::FieldToGrid {
                field: Box::new(FieldExpr::PosX),
                voxel_size: 0.5,
                bounds_min: [-1.0; 3],
                bounds_max: [1.0; 3],
            },
        )],
        "vol",
    );
    let vol = volume_of(eval(&g, "vol"));
    assert_eq!(vol.dims, [4, 4, 4]);
    // x centers are -0.75, -0.25, 0.25, 0.75.
    for z in 0..4 {
        for y in 0..4 {
            for x in 0..4 {
                let expect = -0.75 + 0.5 * x as f32;
                let got = vol.density[x + 4 * (y + 4 * z)];
                assert!((got - expect).abs() < 1e-6, "PosX grid at {x}: {got} vs {expect}");
            }
        }
    }
    // Points sources: DistributePointsOnFaces over a cube mesh node chain is
    // heavy; use MeshToPoints? Instead build points via GridToPoints chain.
    let g2 = graph(
        vec![
            ("vol", GeoNodeKind::VolumeCube { center: [0.0; 3], size: 1.0, voxel_size: 0.5, value: 1.0 }),
            ("pts", GeoNodeKind::GridToPoints { volume: "vol".into(), threshold: 0.5 }),
            (
                "sdf",
                GeoNodeKind::PointsToSdfGrid {
                    points: "pts".into(),
                    voxel_size: 0.5,
                    bounds_min: [-1.0; 3],
                    bounds_max: [1.0; 3],
                },
            ),
            (
                "rast",
                GeoNodeKind::RasterizePoints {
                    points: "pts".into(),
                    voxel_size: 0.5,
                    radius: 0.3,
                    bounds_min: [-1.0; 3],
                    bounds_max: [1.0; 3],
                },
            ),
        ],
        "sdf",
    );
    let sdf = volume_of(eval(&g2, "sdf"));
    // Center voxel (0,0,0)+cell centers near origin: nearest sample within ~0.44.
    let center_min = sdf.density.iter().cloned().fold(f32::INFINITY, f32::min);
    assert!(center_min < 0.45, "SDF near points small: {center_min}");
    assert!(sdf.density.iter().all(|v| v.is_finite() && *v >= 0.0));
    let rast = volume_of(eval(&g2, "rast"));
    let active = rast.density.iter().filter(|v| **v > 0.5).count();
    assert!(active >= 8 && active <= 64, "rasterized cells within radius: {active}");
    assert!(rast.density.iter().all(|v| *v == 0.0 || *v == 1.0));
}
