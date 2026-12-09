//! Parity & CEGAR Integration Tests derived from Forma reference Python benchmark suites:
//! - 12 Canonical CAD Tasks (`bench/tasks.py` + `bench/gate_verify.py`): expected bbox, watertightness,
//!   0 non-manifold edges, analytical volume bounds, 16-layer closed Z-sliceability, and GLB round-trip
//!   Chamfer / Hausdorff-99 / Generalized Winding Number IoU / Normal Consistency parity.
//! - 6 CEGAR Adversarial Corner-Case Families (`bench/colab_autoresearch_w4.py` Track 2):
//!   radial fin arrays, +/-45° diagonal crossing fins, 1e-4 micro-scale solids, curved-tool CSG,
//!   chained boolean/bevel/shell ops, and high-chart LSCM UV non-overlap (`verify_uv_layout`).

use geometry::core::import::import_mesh_bytes;
use geometry::core::{
    check_sliceability, verify_mesh_against_reference, verify_uv_layout, MeshInvariants, Scene,
    VerifyOptions,
};
use geometry::lang::{eval_script, Dialect};

struct CanonicalTask {
    id: &'static str,
    script: &'static str,
    expected_bbox: ([f64; 3], [f64; 3]),
    volume_range: (f64, f64),
}

const CANONICAL_12: &[CanonicalTask] = &[
    CanonicalTask {
        id: "flange_plate",
        script: "p = box(4, 2, 0.4) | cut(cyl(0.5, 1)) | cut(cyl(0.25, 1), at=[(1.4,0.5,0), (-1.4,0.5,0), (1.4,-0.5,0), (-1.4,-0.5,0)])",
        expected_bbox: ([-2.0, -1.0, -0.2], [2.0, 1.0, 0.2]),
        volume_range: (2.40, 2.75),
    },
    CanonicalTask {
        id: "l_bracket",
        script: "p = box(2, 1, 0.4, at=(0,0,-0.8)) | add(box(0.4, 1, 2, at=(-0.8,0,0))) | cut(cyl(0.25, 1, at=(0.4,0,-0.8))) | cut(cyl(0.25, 1, axis=x, at=(-0.8,0,0.4)))",
        expected_bbox: ([-1.0, -0.5, -1.0], [1.0, 0.5, 1.0]),
        volume_range: (1.20, 1.40),
    },
    CanonicalTask {
        id: "pipe_tee",
        script: "p = cyl(0.6, 4, segs=28, axis=x) | add(cyl(0.5, 2, segs=28, z0=0)) | cut(cyl(0.4, 4.4, segs=28, axis=x)) | cut(cyl(0.32, 2.4, segs=28, z0=0))",
        expected_bbox: ([-2.0, -0.6, -0.6], [2.0, 0.6, 2.0]),
        volume_range: (2.75, 3.60),
    },
    CanonicalTask {
        id: "slotted_block",
        script: "p = box(3, 2, 1.2) | cut(box(3.4, 1, 0.7, at=(0,0,0.45))) | cut(cyl(0.25, 2.6, axis=y, at=(0,0,-0.2)))",
        expected_bbox: ([-1.5, -1.0, -0.6], [1.5, 1.0, 0.6]),
        volume_range: (5.20, 5.80),
    },
    CanonicalTask {
        id: "stepped_shaft",
        script: "p = revolve([(0.9,0),(0.9,0.4),(0.5,0.4),(0.5,1.6),(0.75,1.6),(0.75,2.2),(0.4,2.2),(0.4,3.2),(0.25,3.2),(0.25,3.6)], segs=32)",
        expected_bbox: ([-0.9, -0.9, 0.0], [0.9, 0.9, 3.6]),
        volume_range: (3.30, 3.75),
    },
    CanonicalTask {
        id: "table_frame",
        script: "p = box(2.4, 1.4, 0.12, z0=0.88) | add(box(0.12, 0.12, 0.88, z0=0), at=[(-1.04,-0.54,0),(1.04,-0.54,0),(-1.04,0.54,0),(1.04,0.54,0)])",
        expected_bbox: ([-1.2, -0.7, 0.0], [1.2, 0.7, 1.0]),
        volume_range: (0.43, 0.48),
    },
    CanonicalTask {
        id: "beveled_enclosure",
        script: "p = box(2.4, 1.6, 1.0, z0=0) | bevel(vertical, 0.15, 3) | shell(0.15)",
        expected_bbox: ([-1.2, -0.8, 0.0], [1.2, 0.8, 1.0]),
        volume_range: (1.20, 2.15),
    },
    CanonicalTask {
        id: "hex_nut",
        script: "p = cyl(1.0, 0.8, segs=6) | bevel(outer_rim, 0.1, 1) | cut(cyl(0.5, 1.2))",
        expected_bbox: ([-1.0, -0.866, -0.4], [1.0, 0.866, 0.4]),
        volume_range: (1.20, 1.65),
    },
    CanonicalTask {
        id: "subdiv_mug",
        script: "p = cyl(0.6, 1.4, z0=0) | add(arc_tube(center=(0.55,0,0.70), rx=0.42, rz=0.35, start=-90, end=90, r=0.08)) | cut(cyl(0.48, 1.4, z0=0.14))",
        expected_bbox: ([-0.6, -0.6, 0.0], [1.05, 0.6, 1.4]),
        volume_range: (0.60, 0.85),
    },
    CanonicalTask {
        id: "pedestal_bowl",
        script: "p = revolve([(0.55,0),(0.55,0.15),(0.22,0.15),(0.22,0.60),(0.35,0.60),(1.0,1.30),(0.90,1.30),(0.30,0.70)], segs=48)",
        expected_bbox: ([-1.0, -1.0, 0.0], [1.0, 1.0, 1.3]),
        volume_range: (0.45, 0.80),
    },
    CanonicalTask {
        id: "arched_bridge",
        script: "p = box(4, 1.2, 1.6, z0=0) | bevel(top_rim, 0.1, 2) | cut(cyl(1.1, 2, axis=y))",
        expected_bbox: ([-2.0, -0.6, 0.0], [2.0, 0.6, 1.6]),
        volume_range: (4.90, 5.80),
    },
    CanonicalTask {
        id: "chess_pawn",
        script: "zj = 2.02 - sqrt(0.38*0.38 - 0.20*0.20)\np = revolve([(0.65,0),(0.65,0.20),(0.55,0.20),(0.28,0.70),(0.20,1.40),(0.36,1.40),(0.36,1.55),(0.20,1.55),(0.20,zj),(0.30,1.79),(0.36,1.90),(0.38,2.02),(0.35,2.17),(0.27,2.29),(0.14,2.37),(0,2.40)], segs=32)",
        expected_bbox: ([-0.65, -0.65, 0.0], [0.65, 0.65, 2.4]),
        volume_range: (0.92, 1.02),
    },
];

#[test]
fn canonical_12_tasks_match_bbox_volume_sliceability_and_glb_verify_parity() {
    for task in CANONICAL_12 {
        let mut sc = Scene::new();
        let obs = eval_script(&mut sc, Dialect::Pipe, task.script)
            .unwrap_or_else(|e| panic!("task '{}' failed eval: {e}", task.id));
        assert!(obs.ok, "task '{}' observation not ok: {:?}", task.id, obs);

        let part_name = sc.last_part_name().unwrap_or("p");
        let mesh = sc.get_part(part_name).expect("part in scene");
        let inv = MeshInvariants::compute(mesh);
        assert!(
            inv.watertight && inv.consistent_winding && inv.non_manifold_edges == 0,
            "task '{}' invalid topology: WT={} CW={} NM={}",
            task.id,
            inv.watertight,
            inv.consistent_winding,
            inv.non_manifold_edges
        );
        assert!(
            inv.volume >= task.volume_range.0 && inv.volume <= task.volume_range.1,
            "task '{}' volume {:.4} outside expected {:?}",
            task.id,
            inv.volume,
            task.volume_range
        );

        for ax in 0..3 {
            assert!(
                (inv.bbox_min[ax] - task.expected_bbox.0[ax]).abs() <= 0.08,
                "task '{}' bbox_min[{}] {:.4} != {:.4}",
                task.id,
                ax,
                inv.bbox_min[ax],
                task.expected_bbox.0[ax]
            );
            assert!(
                (inv.bbox_max[ax] - task.expected_bbox.1[ax]).abs() <= 0.08,
                "task '{}' bbox_max[{}] {:.4} != {:.4}",
                task.id,
                ax,
                inv.bbox_max[ax],
                task.expected_bbox.1[ax]
            );
        }

        let slice = check_sliceability(mesh, 16);
        assert!(
            slice.passed,
            "task '{}' failed 16-layer sliceability: {:?}",
            task.id, slice
        );

        let glb = sc.export_mesh_bytes(mesh, "glb").expect("glb export");
        let roundtrip = import_mesh_bytes(&glb, "glb").expect("glb reimport");
        let opts = VerifyOptions {
            expected_bbox: Some(task.expected_bbox),
            ..Default::default()
        };
        let vr = verify_mesh_against_reference(&roundtrip, mesh, &opts);
        assert!(
            vr.passed,
            "task '{}' GLB roundtrip verify failed: reasons={:?} iou={:.3} nc={:.3} cd={:.4}",
            task.id,
            vr.fail_reasons,
            vr.volumetric_iou,
            vr.normal_consistency,
            vr.chamfer
        );
    }
}

#[test]
fn cegar_six_adversarial_families_produce_valid_solids_and_clean_uvs() {
    let cases: &[(&str, &str)] = &[
        (
            "radial_fin_array",
            "hub = cyl(0.5, 1.2, segs=24)\nfin = box(0.7, 0.14, 0.8)\nfins = fin | radial(count=6, r=0.55, axis=z, union=true)\nres = hub | add(fins)",
        ),
        (
            "diagonal_pm45_fins",
            "base = cyl(0.4, 2.0, segs=16)\na = box(2.4, 0.16, 1.4) | rot(0, 0, 45)\nb = box(2.4, 0.16, 1.4) | rot(0, 0, -45)\nres = base | add(a) | add(b)",
        ),
        (
            "micro_scale_1e4",
            "res = box(0.004, 0.003, 0.002) | cut(cyl(0.0008, 0.004, segs=16))",
        ),
        (
            "curved_tool_csg",
            "block = box(2.4, 2.4, 1.2)\nt = torus(R=0.8, r=0.25, segs=24)\nres = block | cut(t) | cut(cyl(0.35, 2.0, segs=24))",
        ),
        (
            "multi_op_chain",
            "res = box(2.2, 1.6, 1.0, z0=0) | bevel(vertical, 0.18, 2) | shell(0.14) | cut(cyl(0.25, 1.4, axis=x, at=(0,0,0.5)))",
        ),
        (
            "high_chart_uv_nesting",
            "res = box(3.0, 2.0, 0.8, z0=0) | bevel(top_rim, 0.08, 2) | cut(cyl(0.3, 1.2, segs=20)) | unwrap(45, 0.01)",
        ),
    ];

    for (name, script) in cases {
        let mut sc = Scene::new();
        let obs = eval_script(&mut sc, Dialect::Pipe, script)
            .unwrap_or_else(|e| panic!("CEGAR '{name}' failed: {e}"));
        assert!(obs.ok, "CEGAR '{name}' not ok");
        let mesh = sc.get_part("res").expect("res part");
        let inv = MeshInvariants::compute(mesh);
        assert!(
            inv.watertight && inv.consistent_winding && inv.non_manifold_edges == 0,
            "CEGAR '{name}' invalid topology: {:?}",
            inv
        );
        if *name == "high_chart_uv_nesting" {
            let uv_audit = verify_uv_layout(mesh);
            assert!(
                uv_audit.has_uvs && uv_audit.clean && uv_audit.oob_uvs == 0,
                "CEGAR high-chart UV overlap/OOB failed: {:?}",
                uv_audit
            );
        } else {
            let slice = check_sliceability(mesh, 10);
            assert!(slice.passed, "CEGAR '{name}' sliceability failed: {:?}", slice);
        }
    }
}
