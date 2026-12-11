//! Bevel entry points and prism/general dispatch.
use super::super::*;

use super::general::bevel_general_polyhedron;
use super::prism::{try_bevel_vertical_prism, try_bevel_z_rims};

/// Exact polyhedral edge bevel supporting:
/// - Vertical edges on box/prismatic solids (exact circular corner fillet with `segments`)
/// - Top / bottom / outer rim edges on boxes, prisms, and cylinders (exact chamfer/fillet profile)
/// - General sharp-edge bevels on arbitrary convex/manifold polyhedra.
pub fn bevel_edges(
    mesh: &PolyMesh,
    sel: &EdgeSelector,
    width: f64,
    segments: usize,
    op_id: u32,
) -> Result<PolyMesh, String> {
    bevel_edges_with_warning(mesh, sel, width, segments, op_id).map(|(m, _)| m)
}

/// Bevel selected edges, optionally returning a non-fatal warning (e.g. when `segments > 1`
/// is requested on the general 1-segment chamfer fallback).
pub fn bevel_edges_with_warning(
    mesh: &PolyMesh,
    sel: &EdgeSelector,
    width: f64,
    segments: usize,
    op_id: u32,
) -> Result<(PolyMesh, Option<String>), String> {
    let (out, warning) = bevel_edges_unchecked(mesh, sel, width, segments, op_id)?;
    // Never trade a closed solid for an open or non-manifold one. When the edges leave
    // almost no room (the width collapses to ~0), the chamfer can tear the surface instead.
    let before = crate::invariants::MeshInvariants::compute(mesh);
    if before.watertight && before.non_manifold_edges == 0 {
        let after = crate::invariants::MeshInvariants::compute(&out);
        if !after.watertight || after.non_manifold_edges > 0 {
            let room = warning
                .as_deref()
                .filter(|w| w.contains("clamped to"))
                .map(|_| " (there is almost no room between these edges)")
                .unwrap_or("");
            return Err(format!(
                "bevel: width={width} would leave an open surface ({} boundary, {} non-manifold edges){room}; \
                 use a smaller width, select fewer edges, or bevel before adding fine detail",
                after.boundary_edges, after.non_manifold_edges
            ));
        }
        // A width squeezed by neighbouring edges can also fold faces through each other (#241).
        // Only then is the (costlier) self-intersection test run, and only a bevel that turns a
        // clean input into a self-intersecting one is rejected.
        if warning.as_deref().is_some_and(|w| w.contains("clamped to")) {
            use crate::boolean::{
                check_self_intersections_with_witness, OverlapCheck, SELF_INTERSECTION_BUDGET,
            };
            if let (OverlapCheck::Overlap, at) =
                check_self_intersections_with_witness(&out, SELF_INTERSECTION_BUDGET)
            {
                if check_self_intersections_with_witness(mesh, SELF_INTERSECTION_BUDGET).0
                    == OverlapCheck::Clear
                {
                    let near = at
                        .filter(|p| p.is_finite())
                        .map(|p| format!(" near ({:.3}, {:.3}, {:.3})", p.x, p.y, p.z))
                        .unwrap_or_default();
                    return Err(format!(
                        "bevel: width={width} folds faces through each other{near} (there is almost no room between \
                         these edges); use a smaller width, select fewer edges, or bevel before adding fine detail"
                    ));
                }
            }
        }
    }
    Ok((out, warning))
}

pub(crate) fn bevel_edges_unchecked(
    mesh: &PolyMesh,
    sel: &EdgeSelector,
    width: f64,
    segments: usize,
    op_id: u32,
) -> Result<(PolyMesh, Option<String>), String> {
    if width <= 1e-7 {
        return Ok((mesh.clone(), None));
    }
    let mut warnings: Vec<String> = Vec::new();
    let clamped_segs = segments.clamp(1, 8);
    if segments != clamped_segs {
        warnings.push(format!(
            "bevel: segs={segments} clamped to {clamped_segs} (supported range 1..=8)"
        ));
    }
    let segments = clamped_segs;
    let edges = sel.select(mesh);
    if edges.is_empty() {
        return Err("bevel: edge selector matched 0 edges".into());
    }

    let join_warnings = |ws: Vec<String>| -> Option<String> {
        if ws.is_empty() {
            None
        } else {
            Some(ws.join("; "))
        }
    };

    // Specialized exact path 1: Vertical edges of a Z-prism/box (with or without holes)
    if matches!(sel, EdgeSelector::Vertical) {
        if let Some((filleted, clamped_w)) = try_bevel_vertical_prism(mesh, width, segments, op_id)
        {
            if let Some(w_used) = clamped_w {
                warnings.push(format!(
                    "bevel: width={width} clamped to {w_used:.4} to fit edge geometry"
                ));
            }
            return Ok((filleted, join_warnings(warnings)));
        }
    }

    // Specialized exact path 2: TopRim / BottomRim / OuterRim on a Z-prism/box/cylinder
    if matches!(
        sel,
        EdgeSelector::TopRim | EdgeSelector::BottomRim | EdgeSelector::OuterRim
    ) {
        let do_top = matches!(sel, EdgeSelector::TopRim | EdgeSelector::OuterRim);
        let do_bot = matches!(sel, EdgeSelector::BottomRim | EdgeSelector::OuterRim);
        if let Some((mut beveled, clamped_w)) =
            try_bevel_z_rims(mesh, width, segments, do_top, do_bot, op_id)
        {
            if let Some(w_used) = clamped_w {
                warnings.push(format!(
                    "bevel: width={width} clamped to {w_used:.4} to fit edge geometry"
                ));
            }
            // Intersect with the original as the left operand to retain its faces
            // and material boundaries, including boundaries inside a planar cap.
            let base_material = mesh.faces[0].mat_id;
            if mesh.faces.iter().any(|face| face.mat_id != base_material) {
                beveled = boolean_op(mesh, &beveled, BoolOp::Intersect, None, op_id)?;
            } else if base_material != 0 {
                for face in &mut beveled.faces {
                    face.mat_id = base_material;
                }
            }
            return Ok((beveled, join_warnings(warnings)));
        }
    }

    // General path: chamfer/bevel arbitrary selected edges via vertex-split & corner bridging
    if segments > 1 {
        warnings.push(format!(
            "bevel: segs={segments} is only supported on prism/rim edges; fell back to 1-segment chamfer"
        ));
    }
    let (out, clamped_w) = bevel_general_polyhedron(mesh, &edges, width, op_id)?;
    if let Some(w_used) = clamped_w {
        warnings.push(format!(
            "bevel: width={width} clamped to {w_used:.4} to fit edge geometry"
        ));
    }
    Ok((out, join_warnings(warnings)))
}
