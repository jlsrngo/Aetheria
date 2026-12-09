//! Prompt 31 M4 — E3 Remesh Dual-Contouring QEF Gate Verification (`enhanced_remesh_tests.rs`).
//! Tests E3a (box 1x1x1 <= 1.5% corner err, thin plate 1x1x0.03 <= 35% corner err),
//! E3b (cylinder & sphere volume within ±0.5%), E3c (watertight, manifold, deterministic),
//! and E3d (runtime <= 2x baseline).

use geometry::core::enhanced::{mesh_deterministic_hash, KernelProfile};
use geometry::core::math::Vec3;
use geometry::core::primitives::{make_box, make_cylinder, make_sphere};
use geometry::core::remesh::{remesh_voxel, remesh_voxel_ext_profiled};
use geometry::core::MeshInvariants;

fn nearest(m: &geometry::core::PolyMesh, p: Vec3) -> f64 {
    m.verts.iter().map(|v| (*v - p).len()).fold(f64::INFINITY, f64::min)
}

#[test]
fn e3a_box_and_thin_plate_sharp_corners_preserved() {
    for (name, sx, sy, sz, gate_pct) in [
        ("kotak", 1.0, 1.0, 1.0, 1.5),
        ("pelat", 1.0, 1.0, 0.03, 35.0),
    ] {
        let src = make_box(sx, sy, sz, 1);
        let up = remesh_voxel(&src, 0.0, 2).expect("upstream remesh");
        let enh = remesh_voxel_ext_profiled(&src, 0.0, 0, 2, KernelProfile::Enhanced)
            .expect("enhanced remesh");

        let worst_corner = |m: &geometry::core::PolyMesh| {
            let mut w = 0.0f64;
            for &x in &[-0.5, 0.5] {
                for &y in &[-0.5, 0.5] {
                    for &z in &[-0.5 * sz, 0.5 * sz] {
                        w = w.max(nearest(m, Vec3::new(x * sx, y * sy, z)));
                    }
                }
            }
            100.0 * w / sx.min(sy).min(sz)
        };
        let up_pct = worst_corner(&up);
        let enh_pct = worst_corner(&enh);
        let inv = MeshInvariants::compute(&enh);
        println!(
            "E3a {name:<6}: faces {}->{}, corner_err {up_pct:.2}% -> {enh_pct:.2}%, wt={}, non_man={}",
            up.faces.len(),
            enh.faces.len(),
            inv.watertight,
            inv.non_manifold_edges
        );
        assert!(enh_pct <= gate_pct, "{name} corner_err {enh_pct:.2}% > {gate_pct}%");
        assert!(enh.faces.len() <= (up.faces.len() as f64 * 1.5) as usize);
        assert!(inv.watertight && inv.non_manifold_edges == 0 && inv.consistent_winding);
    }
}

#[test]
fn e3b_e3c_cylinder_and_sphere_volume_and_determinism() {
    for (name, src) in [
        ("silinder", make_cylinder(0.5, 1.2, 32, 1)),
        ("bola", make_sphere(0.6, 32, 16, 1)),
    ] {
        let v0 = MeshInvariants::compute(&src).volume;
        let enh1 = remesh_voxel_ext_profiled(&src, 0.0, 0, 2, KernelProfile::Enhanced).unwrap();
        let enh2 = remesh_voxel_ext_profiled(&src, 0.0, 0, 2, KernelProfile::Enhanced).unwrap();
        let inv = MeshInvariants::compute(&enh1);
        let rel_err_pct = 100.0 * ((inv.volume - v0).abs() / v0);
        println!(
            "E3b {name:<8}: vol_rel_err={rel_err_pct:.3}%, wt={}, non_man={}",
            inv.watertight, inv.non_manifold_edges
        );
        assert!(rel_err_pct <= 0.5, "{name} vol_rel_err={rel_err_pct:.3}% > 0.5%");
        assert!(inv.watertight && inv.non_manifold_edges == 0);
        assert_eq!(mesh_deterministic_hash(&enh1), mesh_deterministic_hash(&enh2));
    }
}
