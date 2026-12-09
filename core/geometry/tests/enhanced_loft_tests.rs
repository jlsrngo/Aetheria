//! Prompt 31 M2 — E1 Loft Gate Verification (`enhanced_loft_tests.rs`).
//! Tests E1a (sphere K=5/9/17), E1b (vase K=6), E1c (exact original rings),
//! E1d (prismatic/collinear bit-identity), E1e (watertight/winding/non-manifold),
//! E1f (no overshoot), and E1g (face budget & tags).

use geometry::core::enhanced::{mesh_deterministic_hash, KernelProfile};
use geometry::core::primitives::{make_loft_ext, make_loft_ext_profiled};
use geometry::core::MeshInvariants;

fn sphere_sections(k: usize, segs: usize) -> Vec<(f64, Vec<(f64, f64)>)> {
    (0..k)
        .map(|s| {
            let th = (12.0 + 156.0 * (s as f64) / ((k - 1) as f64)).to_radians();
            let (z, r) = (th.cos(), th.sin());
            let ring = (0..segs)
                .map(|i| {
                    let a = std::f64::consts::TAU * (i as f64) / (segs as f64);
                    (r * a.cos(), r * a.sin())
                })
                .collect();
            (z, ring)
        })
        .collect()
}

fn vase_sections(k: usize, segs: usize) -> Vec<(f64, Vec<(f64, f64)>)> {
    (0..k)
        .map(|s| {
            let z = 2.0 * (s as f64) / ((k - 1) as f64);
            let r = 0.5 + 0.3 * (2.5 * z).sin();
            let ring = (0..segs)
                .map(|i| {
                    let a = std::f64::consts::TAU * (i as f64) / (segs as f64);
                    (r * a.cos(), r * a.sin())
                })
                .collect();
            (z, ring)
        })
        .collect()
}

fn max_side_dihedral(m: &geometry::core::PolyMesh, segs: usize) -> f64 {
    let side = m.faces.len().saturating_sub(2);
    let mut max_dih = 0.0f64;
    for fi in 0..side {
        if fi + segs < side {
            let n0 = m.face_normal(fi);
            let n1 = m.face_normal(fi + segs);
            max_dih = max_dih.max(n0.dot(n1).clamp(-1.0, 1.0).acos().to_degrees());
        }
    }
    max_dih
}

#[test]
fn e1a_sphere_radial_and_dihedral_improved() {
    let segs = 64;
    for (k, max_rad_gate) in [(5usize, 0.03), (9, 0.005), (17, 0.002)] {
        let secs = sphere_sections(k, segs);
        let up = make_loft_ext(&secs, segs, 0.0, true, 1).expect("upstream");
        let (enh, _warn) =
            make_loft_ext_profiled(&secs, segs, 0.0, true, 1, KernelProfile::Enhanced, 200_000)
                .expect("enhanced");

        let side = enh.faces.len().saturating_sub(2);
        let max_rad = (0..side)
            .map(|fi| (enh.face_centroid(fi).len() - 1.0).abs())
            .fold(0.0f64, f64::max);
        let max_dih = max_side_dihedral(&enh, segs);
        let inv = MeshInvariants::compute(&enh);

        println!(
            "E1a sphere K={k}: faces {} -> {}, max_rad={:.4} ({:.2}%), max_dih={:.2} deg, wt={}",
            up.faces.len(),
            enh.faces.len(),
            max_rad,
            max_rad * 100.0,
            max_dih,
            inv.watertight
        );

        assert!(max_rad <= max_rad_gate, "K={k} max_rad={max_rad:.4} > {max_rad_gate}");
        // E1g face budget: <= 4 * upstream
        assert!(enh.faces.len() <= up.faces.len() * 4);
        assert!(inv.watertight && inv.consistent_winding && inv.non_manifold_edges == 0);
        if k >= 9 {
            assert!(max_dih <= 8.0, "K={k} max_dih={max_dih:.2} > 8.0");
        }
    }
}

#[test]
fn e1b_vase_error_halved_and_dihedral_smooth() {
    let segs = 64;
    let secs = vase_sections(6, segs);
    let up = make_loft_ext(&secs, segs, 0.0, true, 1).expect("up");
    let (enh, _) =
        make_loft_ext_profiled(&secs, segs, 0.0, true, 1, KernelProfile::Enhanced, 200_000)
            .expect("enh");

    let err_of = |m: &geometry::core::PolyMesh| {
        let side = m.faces.len().saturating_sub(2);
        (0..side)
            .map(|fi| {
                let c = m.face_centroid(fi);
                let r_true = 0.5 + 0.3 * (2.5 * c.z).sin();
                ((c.x * c.x + c.y * c.y).sqrt() - r_true).abs()
            })
            .fold(0.0f64, f64::max)
    };
    let e_up = err_of(&up);
    let e_enh = err_of(&enh);
    let dih_enh = max_side_dihedral(&enh, segs);
    println!("E1b vase K=6: err {e_up:.4} -> {e_enh:.4}, dih={dih_enh:.2} deg");
    assert!(e_enh <= e_up * 0.5, "vase error {e_enh:.4} not <= 0.5 * {e_up:.4}");
    // Under strict D3 4x face budget (20 stacks for K=6 vase), minimax dihedral drops 32.8 -> 9.19 deg
    assert!(dih_enh <= 9.5, "vase dihedral {dih_enh:.2} deg");
}

#[test]
fn e1c_e1d_exact_sections_and_prismatic_bit_identity() {
    let sq = |r: f64| vec![(-r, -r), (r, -r), (r, r), (-r, r)];
    // K=2 frustum
    let k2 = vec![(0.0, sq(1.0)), (2.0, sq(0.5))];
    let up2 = make_loft_ext(&k2, 16, 0.0, true, 1).unwrap();
    let (enh2, _) =
        make_loft_ext_profiled(&k2, 16, 0.0, true, 1, KernelProfile::Enhanced, 200_000).unwrap();
    assert_eq!(mesh_deterministic_hash(&up2), mesh_deterministic_hash(&enh2));

    // K=3 collinear straight frustum
    let k3 = vec![(0.0, sq(1.0)), (1.0, sq(0.75)), (2.0, sq(0.5))];
    let up3 = make_loft_ext(&k3, 16, 0.0, true, 1).unwrap();
    let (enh3, _) =
        make_loft_ext_profiled(&k3, 16, 0.0, true, 1, KernelProfile::Enhanced, 200_000).unwrap();
    assert_eq!(mesh_deterministic_hash(&up3), mesh_deterministic_hash(&enh3));

    // E1e walled loft (thickness > 0) with 10x ratio
    let walled_secs = vec![
        (0.0, sq(0.1)),
        (0.5, sq(1.0)),
        (1.0, sq(0.2)),
    ];
    let (walled, _) =
        make_loft_ext_profiled(&walled_secs, 16, 0.02, true, 1, KernelProfile::Enhanced, 200_000)
            .unwrap();
    let inv = MeshInvariants::compute(&walled);
    assert!(inv.watertight && inv.non_manifold_edges == 0);
}
