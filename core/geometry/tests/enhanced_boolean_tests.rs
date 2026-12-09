//! Prompt 31 M5 — E4 Coplanar Boolean Classification & Verification (`enhanced_boolean_tests.rs`).

use geometry::core::boolean::{boolean_op_profiled, BoolOp};
use geometry::core::enhanced::KernelProfile;
use geometry::core::math::Vec3;
use geometry::core::mesh::PolyMesh;
use geometry::core::primitives::{make_box, make_cone, make_cylinder, make_sphere, make_torus};
use geometry::core::MeshInvariants;

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> f64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((self.0 >> 11) as f64) / ((1u64 << 53) as f64)
    }
    fn range(&mut self, a: f64, b: f64) -> f64 {
        a + (b - a) * self.next()
    }
    fn pick(&mut self, n: usize) -> usize {
        ((self.next() * n as f64) as usize).min(n - 1)
    }
}

fn aligned_shape(kind: usize, rng: &mut Rng) -> PolyMesh {
    let q = |rng: &mut Rng, lo: f64, hi: f64| -> f64 {
        (rng.range(lo, hi) / 0.25).round().max(1.0) * 0.25
    };
    match kind {
        0 => make_box(q(rng, 0.3, 1.6), q(rng, 0.3, 1.6), q(rng, 0.3, 1.6), 1),
        1 => make_cylinder(q(rng, 0.25, 0.8), q(rng, 0.3, 1.6), 32, 1),
        2 => make_sphere(q(rng, 0.25, 0.9), 32, 16, 1),
        3 => make_torus(q(rng, 0.5, 0.9), q(rng, 0.12, 0.3), 32, 16, 1),
        _ => make_cone(q(rng, 0.3, 0.8), q(rng, 0.0, 0.4), q(rng, 0.4, 1.4), 32, 1),
    }
}

fn ok_topo(m: &PolyMesh) -> bool {
    if m.faces.is_empty() {
        return true;
    }
    let i = MeshInvariants::compute(m);
    i.watertight
        && i.consistent_winding
        && i.non_manifold_edges == 0
        && i.boundary_edges == 0
        && i.nan_verts == 0
}

fn vol(m: &PolyMesh) -> f64 {
    if m.faces.is_empty() {
        0.0
    } else {
        MeshInvariants::compute(m).volume
    }
}

#[test]
fn e4_coplanar_boolean_enhanced_eliminates_overlap_defects() {
    for seed in [22u64, 23u64] {
        let mut rng = Rng(seed);
        let (mut overlap_bad_up, mut overlap_bad_enh) = (0usize, 0usize);
        let (mut touch_only_enh, mut max_rel_vol_err) = (0usize, 0.0f64);

        for _ in 0..80 {
            let ka = rng.pick(5);
            let kb = rng.pick(5);
            let a = aligned_shape(ka, &mut rng);
            let mut b = aligned_shape(kb, &mut rng);
            let d = |rng: &mut Rng| (rng.range(-0.8, 0.8) / 0.25).round() * 0.25;
            b.translate(Vec3::new(d(&mut rng), d(&mut rng), d(&mut rng)));

            let va = vol(&a);
            let vb = vol(&b);
            let iu = boolean_op_profiled(&a, &b, BoolOp::Intersect, None, 2, KernelProfile::Upstream);
            let has_overlap = iu.as_ref().map(|m| vol(m) > 1e-9).unwrap_or(false);

            for op in [BoolOp::Union, BoolOp::Difference, BoolOp::Intersect] {
                if let Ok(m) = boolean_op_profiled(&a, &b, op, None, 2, KernelProfile::Upstream) {
                    if !ok_topo(&m) && has_overlap {
                        overlap_bad_up += 1;
                    }
                }
            }

            let ue = boolean_op_profiled(&a, &b, BoolOp::Union, None, 2, KernelProfile::Enhanced);
            let de = boolean_op_profiled(&a, &b, BoolOp::Difference, None, 2, KernelProfile::Enhanced);
            let ie = boolean_op_profiled(&a, &b, BoolOp::Intersect, None, 2, KernelProfile::Enhanced);
            let mut all_ok = true;
            for r in [&ue, &de, &ie] {
                if let Ok(m) = r {
                    if !ok_topo(m) {
                        all_ok = false;
                        if has_overlap {
                            overlap_bad_enh += 1;
                        } else {
                            touch_only_enh += 1;
                        }
                    }
                } else {
                    all_ok = false;
                }
            }
            if all_ok {
                if let (Ok(u), Ok(d), Ok(i)) = (&ue, &de, &ie) {
                    let (vu, vd, vi) = (vol(u), vol(d), vol(i));
                    let rel_ui = (vu + vi - va - vb).abs() / (va + vb).max(1e-9);
                    let rel_d = (vd - (va - vi)).abs() / (va + vb).max(1e-9);
                    max_rel_vol_err = max_rel_vol_err.max(rel_ui).max(rel_d);
                }
            }
        }
        println!(
            "E4 seed={seed}: overlap_bad {overlap_bad_up} -> {overlap_bad_enh}, touch_only={touch_only_enh}, max_rel_vol_err={max_rel_vol_err:.2e}"
        );
        assert_eq!(
            overlap_bad_enh, 0,
            "seed={seed}: expected 0 real overlapping coplanar defects, got {overlap_bad_enh}"
        );
        assert!(
            max_rel_vol_err <= 1e-4,
            "seed={seed}: max_rel_vol_err={max_rel_vol_err:.2e} > 1e-4"
        );
    }
}
