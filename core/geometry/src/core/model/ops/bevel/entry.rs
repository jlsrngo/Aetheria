//! Bevel entry points and prism/general dispatch.
use super::super::*;

use super::general::bevel_general_polyhedron;
use super::prism::{try_bevel_vertical_prism, try_bevel_z_rims};

/// Corner miter style for bevel junctions (Blender `bmesh_bevel.cc` miter modes,
/// kernel parity K2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum BevelMiter {
    #[default]
    Sharp,
    Patch,
    Average,
}

/// Full bevel parameter set for [`bevel_edges_ex`] (kernel parity K2).
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct BevelOptions {
    pub width: f64,
    pub segments: usize,
    pub super_r: f64,
    pub miter_outer: BevelMiter,
    pub miter_inner: BevelMiter,
    pub clamp_overlap: bool,
}

impl Default for BevelOptions {
    fn default() -> Self {
        Self {
            width: 0.1,
            segments: 1,
            super_r: 2.0,
            miter_outer: BevelMiter::Sharp,
            miter_inner: BevelMiter::Sharp,
            clamp_overlap: true,
        }
    }
}

/// Bevels selected edges using explicit [`BevelOptions`] (superellipse
/// profile exponent, outer/inner miter modes, and overlap clamping).
pub fn bevel_edges_ex(
    mesh: &PolyMesh,
    sel: &EdgeSelector,
    opts: BevelOptions,
    op_id: u32,
) -> Result<(PolyMesh, Option<String>), String> {
    if !opts.width.is_finite() || opts.width < 0.0 {
        return Err(format!(
            "[CHECK] bevel width must be finite and >= 0 (got {})",
            opts.width
        ));
    }
    if !opts.super_r.is_finite() || opts.super_r <= 0.0 {
        return Err(format!(
            "[CHECK] bevel super_r must be finite and > 0 (got {})",
            opts.super_r
        ));
    }
    let (out, warning) = bevel_edges_unchecked_opts(mesh, sel, opts, op_id)?;
    let width = opts.width;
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
/// Bevel with an explicit superellipse profile exponent (`super_r`: 1 = line
/// chamfer, 2 = circular, >2 bulging square-ish; kernel parity K2). The
/// profile applies to the general polyhedron path; the prism-exact paths
/// (vertical/rim selectors) keep their exact circular profile.
pub fn bevel_edges_with_profile(
    mesh: &PolyMesh,
    sel: &EdgeSelector,
    width: f64,
    segments: usize,
    super_r: f64,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if !super_r.is_finite() || super_r <= 0.0 {
        return Err(format!(
            "[CHECK] bevel super_r must be finite and > 0 (got {super_r})"
        ));
    }
    bevel_edges_unchecked(mesh, sel, width, segments, super_r, op_id).map(|(m, _)| m)
}

pub fn bevel_edges_with_warning(
    mesh: &PolyMesh,
    sel: &EdgeSelector,
    width: f64,
    segments: usize,
    op_id: u32,
) -> Result<(PolyMesh, Option<String>), String> {
    bevel_edges_ex(
        mesh,
        sel,
        BevelOptions {
            width,
            segments,
            ..Default::default()
        },
        op_id,
    )
}

pub(crate) fn bevel_edges_unchecked(
    mesh: &PolyMesh,
    sel: &EdgeSelector,
    width: f64,
    segments: usize,
    super_r: f64,
    op_id: u32,
) -> Result<(PolyMesh, Option<String>), String> {
    bevel_edges_unchecked_opts(
        mesh,
        sel,
        BevelOptions {
            width,
            segments,
            super_r,
            ..Default::default()
        },
        op_id,
    )
}

pub(crate) fn bevel_edges_unchecked_opts(
    mesh: &PolyMesh,
    sel: &EdgeSelector,
    opts: BevelOptions,
    op_id: u32,
) -> Result<(PolyMesh, Option<String>), String> {
    let width = opts.width;
    let segments = opts.segments;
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

    // General path: multi-segment superellipse-profile bevel of arbitrary
    // selected edges via vertex-split & corner bridging (kernel parity K2).
    let (out, clamped_w) = bevel_general_polyhedron(
        mesh,
        &edges,
        BevelOptions {
            segments,
            ..opts
        },
        op_id,
    )?;
    if let Some(w_used) = clamped_w {
        warnings.push(format!(
            "bevel: width={width} clamped to {w_used:.4} to fit edge geometry"
        ));
    }
    Ok((out, join_warnings(warnings)))
}
