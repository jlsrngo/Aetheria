//! E4 — Coplanar Symbolic-Perturbation Recovery for CSG Booleans (`enhanced/boolean.rs`).
//!
//! Per Prompt 31 D7: does NOT rewrite `boolean.rs`. Runs standard `boolean_op` first (zero
//! overhead on all clean generic/touching booleans); only if the result has a topological
//! defect (e.g. overlapping coplanar faces/edges), retries with tiny deterministic irrational
//! perturbations (`~2e-6 * scale`) to break exact coplanar degeneracy while keeping relative
//! volume error well below 1e-4 (E4c).

use crate::boolean::{boolean_op, BoolOp};
use crate::invariants::MeshInvariants;
use crate::math::Vec3;
use crate::mesh::PolyMesh;

fn is_clean_solid(m: &PolyMesh) -> bool {
    if m.faces.is_empty() {
        return true;
    }
    let inv = MeshInvariants::compute(m);
    inv.watertight
        && inv.consistent_winding
        && inv.non_manifold_edges == 0
        && inv.boundary_edges == 0
        && inv.nan_verts == 0
}

/// Runs `boolean_op` with deterministic coplanar SoS perturbation fallback when `Enhanced`.
pub fn boolean_op_enhanced(
    a: &PolyMesh,
    b: &PolyMesh,
    op: BoolOp,
    b_name: Option<&str>,
    op_id: u32,
) -> Result<PolyMesh, String> {
    let base = boolean_op(a, b, op, b_name, op_id);
    if let Ok(ref m) = base {
        if is_clean_solid(m) {
            return base;
        }
    }

    let (ba, bb) = (a.aabb(), b.aabb());
    if !ba.is_valid() || !bb.is_valid() {
        return base;
    }
    let scale = (ba.max.max(bb.max) - ba.min.min(bb.min)).len().max(1e-6);

    // Deterministic irrational micro-perturbations (~2e-6 .. 7e-6 of scene scale)
    // to break exact coplanar face/edge alignments without altering volume beyond ~1e-5.
    const PERTURBS: [([f64; 3], f64); 4] = [
        ([1.7320508e-6, -2.2360679e-6, 1.4142135e-6], 1.0 + 1.1e-6),
        ([-2.6457513e-6, 1.7320508e-6, -1.9129311e-6], 1.0 - 1.3e-6),
        ([3.1622776e-6, 2.4494897e-6, -2.8284271e-6], 1.0 + 2.3e-6),
        ([-5.1961524e-6, -3.7416573e-6, 4.1231056e-6], 1.0 + 3.7e-6),
    ];

    let center_b = b.aabb().center();
    for &(shift, s_fac) in &PERTURBS {
        let mut b_nudged = b.clone();
        let d = Vec3::new(shift[0] * scale, shift[1] * scale, shift[2] * scale);
        b_nudged.translate(Vec3::new(-center_b.x, -center_b.y, -center_b.z));
        b_nudged.scale(Vec3::new(s_fac, s_fac, s_fac));
        b_nudged.translate(center_b + d);
        if let Ok(cand) = boolean_op(a, &b_nudged, op, b_name, op_id) {
            if is_clean_solid(&cand) {
                return Ok(cand);
            }
        }
    }

    base
}
