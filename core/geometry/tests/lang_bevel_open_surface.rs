//! A bevel must never return an open or self-intersecting surface from a closed solid:
//! either it produces a valid watertight manifold (positive volume, zero self-intersections),
//! or it fails cleanly with `"would leave an open surface"`.

use geometry::boolean::{check_self_intersections, OverlapCheck, SELF_INTERSECTION_BUDGET};
use geometry::core::{MeshInvariants, Scene};
use geometry::lang::{eval_script, Dialect};

#[test]
fn bevel_never_opens_a_closed_solid() {
    for src in [
        "x = torus(0.69,0.39) | cut(torus(0.70,0.20), at=(-0.89,-1.57,-0.02)) | bevel(\"all\", 0.10)",
        "x = gear(22, module=0.64, h=0.14) | bevel(\"all\", 0.24) | bevel(\"all\", 0.22) | bevel(\"top_rim\", 0.29)",
    ] {
        let mut s = Scene::new();
        match eval_script(&mut s, Dialect::Pipe, src) {
            Ok(_) => {
                let mesh = s.get_part("x").expect("part x exists");
                let inv = MeshInvariants::compute(mesh);
                assert!(
                    inv.watertight && inv.non_manifold_edges == 0 && inv.boundary_edges == 0,
                    "{src} -> open/non-manifold: {inv:?}"
                );
                assert!(inv.volume > 0.0, "{src} -> non-positive volume: {}", inv.volume);
                assert_eq!(
                    check_self_intersections(mesh, SELF_INTERSECTION_BUDGET),
                    OverlapCheck::Clear,
                    "{src} -> self-intersection detected"
                );
            }
            Err(err) => {
                assert!(err.contains("would leave an open surface"), "{err}");
            }
        }
    }
    let mut s = Scene::new();
    eval_script(&mut s, Dialect::Pipe, "y = box(2, 2, 1) | bevel(\"all\", 0.2)").unwrap();
}
