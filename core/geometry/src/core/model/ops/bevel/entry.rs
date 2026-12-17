//! Bevel entry points and prism/general dispatch.
use super::super::*;

use super::general::bevel_profile_samples_curve;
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

/// Bevel amount interpretation (Blender `BEVEL_AMT_*`, kernel parity K2).
/// - `Offset`: perpendicular profile offset along each adjacent face.
/// - `Width`: distance between the two outer bevel edges (`w / |2 sin(theta/2)|`,
///   Blender `BEVEL_AMT_WIDTH` in `bmesh_bevel.cc`).
/// - `Depth`: perpendicular depth from original edge (`d / |cos(theta/2)|`,
///   Blender `BEVEL_AMT_DEPTH` in `bmesh_bevel.cc`).
/// - `Percent`: percent of adjacent/beveled edge length.
/// - `Absolute`: leg-slide distance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum BevelAmountType {
    #[default]
    Offset,
    Percent,
    Absolute,
    Depth,
    Width,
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
    #[serde(default)]
    pub amount_type: BevelAmountType,
    /// Harden bevel-face normals (Blender `harden_normals`): bevel strip
    /// and corner faces are tagged `flat_shaded` so corner normals stay
    /// at the exact face normal. General and prism paths; vertex-only
    /// bevels take the harden flag on `bevel_vertices_with_warning`.
    #[serde(default)]
    pub harden_normals: bool,
    /// Loop slide (Blender `loop_slide`): when exactly one coplanar
    /// intermediate edge lies between two bevel edges at a vertex,
    /// place the sector meeting point on that edge (mean of the two
    /// offset-meet distances along it) instead of the miter bisector.
    /// General path only.
    #[serde(default)]
    pub loop_slide: bool,
    /// Strip material slot (Blender bevel material; audit A10):
    /// -1 (default) inherits the first incident face material;
    /// >= 0 assigns that slot to bevel strip faces. The vertical-prism
    /// path rebuilds materials by transfer and does not apply it.
    #[serde(default = "default_bevel_material")]
    pub material: i32,
    /// Mark bevel strip boundary edges sharp (Blender `mark_sharp`;
    /// audit A10 residual): edges between strip faces and original
    /// faces land in `PolyMesh.sharp_edges` (E16) on edge-bevel paths.
    #[serde(default)]
    pub mark_sharp: bool,
    /// Mark bevel strip boundary edges as UV seams (`PolyMesh.uv_seams`,
    /// Blender `mark_seam`, audit A10).
    #[serde(default)]
    pub mark_seam: bool,
    /// Spread distance for miter corner vertices (Blender `spread`, audit A10).
    #[serde(default)]
    pub spread: f64,
}

fn default_bevel_material() -> i32 {
    -1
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
            amount_type: BevelAmountType::Offset,
            harden_normals: false,
            loop_slide: false,
            material: -1,
            mark_sharp: false,
            mark_seam: false,
            spread: 0.0,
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
    bevel_edges_guarded(mesh, sel, opts, None, None, op_id)
}

/// Bevel with a custom profile curve (kernel parity K2; Blender
/// `CurveProfile`): `curve` is a polyline of `(s, c)` profile
/// coordinates from `(1, 0)` to `(0, 1)`, arc-length resampled to
/// `opts.segments` samples on the general path. Custom curves and
/// non-circular superellipse exponents route to the general path
/// (audit A12); prism-exact paths only serve the circular profile.
pub fn bevel_edges_with_curve_profile(
    mesh: &PolyMesh,
    sel: &EdgeSelector,
    opts: BevelOptions,
    curve: &[[f64; 2]],
    op_id: u32,
) -> Result<(PolyMesh, Option<String>), String> {
    bevel_profile_samples_curve(curve, 1)?; // validation: >= 2 finite points
    bevel_edges_guarded(mesh, sel, opts, Some(curve), None, op_id)
}

/// Bevel with per-edge width weights (kernel parity K2; Blender bevel
/// weights): `weights` maps undirected edges to multipliers of
/// `opts.width` (missing edges default to 1.0, negatives clamp to 0).
/// Coplanar sectors solve the exact offset-line meeting point;
/// non-coplanar sectors scale by the mean bounding-edge weight.
/// Prism-exact paths ignore weights with a warning.
pub fn bevel_edges_weighted(
    mesh: &PolyMesh,
    sel: &EdgeSelector,
    opts: BevelOptions,
    weights: &[(usize, usize, f64)],
    op_id: u32,
) -> Result<(PolyMesh, Option<String>), String> {
    let mut map: std::collections::HashMap<(usize, usize), f64> = std::collections::HashMap::new();
    for &(a, b, w) in weights {
        if a == b {
            return Err(format!("[CHECK] bevel weight edge ({a}, {b}) is degenerate"));
        }
        if !w.is_finite() {
            return Err(format!("[CHECK] bevel weight for edge ({a}, {b}) must be finite (got {w})"));
        }
        map.insert(edge_key(a, b), w.max(0.0));
    }
    bevel_edges_guarded(mesh, sel, opts, None, Some(&map), op_id)
}

fn bevel_edges_guarded(
    mesh: &PolyMesh,
    sel: &EdgeSelector,
    opts: BevelOptions,
    profile_curve: Option<&[[f64; 2]]>,
    edge_weights: Option<&std::collections::HashMap<(usize, usize), f64>>,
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
    if opts.material < -1 || opts.material > u16::MAX as i32 {
        return Err(format!(
            "[CHECK] bevel material must be -1 or in 0..=65535 (got {})",
            opts.material
        ));
    }
    if !opts.spread.is_finite() || opts.spread < 0.0 {
        return Err(format!(
            "[CHECK] bevel spread must be finite and >= 0 (got {})",
            opts.spread
        ));
    }
    let (out, warning) = bevel_edges_unchecked_opts(mesh, sel, opts, profile_curve, edge_weights, op_id)?;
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
    // Route through the guarded entry (audit A11): width validation and
    // the never-trade-a-closed-solid guard were previously bypassed here.
    bevel_edges_ex(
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
    .map(|(m, _)| m)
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

/// Tags rebuilt-prism fillet faces `flat_shaded` for `harden_normals`
/// on the vertical-prism path (whose output rebuilds the whole prism):
/// a face is a fillet face when its normal matches no original face
/// normal (flat walls/caps keep original normals).
/// Mark bevel strip boundary edges sharp in `out.sharp_edges` (audit A10
/// residual; Blender `mark_sharp`): edges shared by exactly one strip
/// face and one original face. Strip faces carry bevel tags on the
/// general/z-rim/vertex paths; the vertical-prism rebuild tags every
/// face, so there strip faces are separated by normal mismatch
/// against all source faces (same heuristic as
/// `harden_prism_fillet_faces` below).
fn bevel_strip_boundary_edges(out: &PolyMesh, src: &PolyMesh) -> Vec<(usize, usize)> {
    let all_bevel_tagged =
        !out.faces.is_empty() && out.faces.iter().all(|f| f.has_tag("bevel"));
    let src_normals: Vec<Vec3> = (0..src.faces.len())
        .map(|fi| src.face_normal(fi))
        .filter(|n| n.len_sq() > 1e-18)
        .collect();
    let is_strip = |fi: usize| -> bool {
        let f = &out.faces[fi];
        let tagged = f.has_tag("bevel") || f.has_tag("bevel_corner") || f.has_tag("bevel_vertex");
        if !tagged {
            return false;
        }
        if !all_bevel_tagged {
            return true;
        }
        let n = out.face_normal(fi);
        n.len_sq() <= 1e-18 || src_normals.iter().all(|sn| n.dot(*sn) < 0.999)
    };
    let strip: Vec<bool> = (0..out.faces.len()).map(is_strip).collect();
    let mut edge_faces: std::collections::HashMap<(usize, usize), Vec<usize>> =
        std::collections::HashMap::new();
    for (fi, f) in out.faces.iter().enumerate() {
        for i in 0..f.verts.len() {
            edge_faces
                .entry(edge_key(f.verts[i], f.verts[(i + 1) % f.verts.len()]))
                .or_default()
                .push(fi);
        }
    }
    edge_faces
        .into_iter()
        .filter_map(|(e, fs)| (fs.len() == 2 && strip[fs[0]] != strip[fs[1]]).then_some(e))
        .collect()
}

pub fn mark_bevel_boundary_sharp(out: &mut PolyMesh, src: &PolyMesh) {
    for e in bevel_strip_boundary_edges(out, src) {
        out.sharp_edges.insert(e);
    }
}

/// Mark bevel strip boundary edges as UV seams in `out.uv_seams` (Blender `mark_seam`, audit A10).
pub fn mark_bevel_boundary_seam(out: &mut PolyMesh, src: &PolyMesh) {
    for e in bevel_strip_boundary_edges(out, src) {
        out.uv_seams.insert(e);
    }
}

fn harden_prism_fillet_faces(src: &PolyMesh, dst: &mut PolyMesh) {
    let src_normals: Vec<Vec3> = (0..src.faces.len())
        .map(|fi| src.face_normal(fi))
        .filter(|n| n.len_sq() > 1e-18)
        .collect();
    for fi in 0..dst.faces.len() {
        let n = dst.face_normal(fi);
        if n.len_sq() <= 1e-18 {
            continue;
        }
        if src_normals.iter().all(|&sn| n.dot(sn) < 0.999) {
            dst.faces[fi].add_tag("flat_shaded");
        }
    }
}

pub(crate) fn bevel_edges_unchecked_opts(
    mesh: &PolyMesh,
    sel: &EdgeSelector,
    opts: BevelOptions,
    profile_curve: Option<&[[f64; 2]]>,
    edge_weights: Option<&std::collections::HashMap<(usize, usize), f64>>,
    op_id: u32,
) -> Result<(PolyMesh, Option<String>), String> {
    let width = opts.width;
    let segments = opts.segments;
    if width <= 1e-7 {
        return Ok((mesh.clone(), None));
    }
    let mut warnings: Vec<String> = Vec::new();
    let clamped_segs = segments.clamp(1, 128);
    if segments != clamped_segs {
        warnings.push(format!(
            "bevel: segs={segments} clamped to {clamped_segs} (supported range 1..=128)"
        ));
    }
    let segments = clamped_segs;
    let edges = sel.select(mesh);
    if edges.is_empty() {
        return Err("bevel: edge selector matched 0 edges".into());
    }
    // Kernel parity K2 amount resolution:
    // - Offset: uniform perpendicular offset.
    // - Width / Depth: Blender `bmesh_bevel.cc` `edge_face_angle(e)` formulas
    //   (`w / |2 sin(theta/2)|` and `d / |cos(theta/2)|`, where `theta = pi - acos(n1.n2)`).
    // - Percent / Absolute: Blender `bmesh_bevel.cc:7009-7026` leg-slide along
    //   adjacent edges (`e->prev->e`, `e->next->e`), projected to perpendicular
    //   offset via `leg_dist * sin(alpha)` where `alpha` is the leg-to-edge angle.
    let mut derived_weights: Option<std::collections::HashMap<(usize, usize), f64>> = None;
    let mut face_edge_scales: Option<std::collections::HashMap<(usize, (usize, usize)), f64>> = None;
    let mut mixed_derived = false;
    let resolve_per_edge = |per_edge: Vec<((usize, usize), f64)>,
                            mixed_flag: &mut bool,
                            weights_out: &mut Option<std::collections::HashMap<(usize, usize), f64>>|
     -> f64 {
        let mut first_w: Option<f64> = None;
        let mut max_w = 0.0f64;
        for &(_, w) in &per_edge {
            if let Some(fw) = first_w {
                if (w - fw).abs() > 1e-9 * (1.0 + fw.abs()) {
                    *mixed_flag = true;
                }
            } else {
                first_w = Some(w);
            }
            max_w = max_w.max(w);
        }
        if *mixed_flag && max_w > 1e-12 {
            let mut map: std::collections::HashMap<(usize, usize), f64> = edge_weights
                .cloned()
                .unwrap_or_default();
            for (ek, we) in per_edge {
                let base_mult = map.get(&ek).copied().unwrap_or(1.0);
                map.insert(ek, (base_mult * (we / max_w)).max(0.0));
            }
            *weights_out = Some(map);
            max_w
        } else {
            first_w.unwrap_or(width)
        }
    };
    let width = match opts.amount_type {
        BevelAmountType::Offset => width,
        BevelAmountType::Percent | BevelAmountType::Absolute => {
            let is_percent = matches!(opts.amount_type, BevelAmountType::Percent);
            // Collect per-(face, edge) leg-slide widths separately so asymmetric legs
            // slide by their own incident face leg distance instead of averaging sides (audit A10).
            let mut edge_legs: std::collections::HashMap<(usize, usize), Vec<(f64, f64)>> =
                std::collections::HashMap::new();
            let mut face_edge_raw: std::collections::HashMap<(usize, (usize, usize)), Vec<f64>> =
                std::collections::HashMap::new();
            for (fi, f) in mesh.faces.iter().enumerate() {
                let k = f.verts.len();
                if k < 3 {
                    continue;
                }
                for i in 0..k {
                    let va = f.verts[i];
                    let vb = f.verts[(i + 1) % k];
                    let ek = edge_key(va, vb);
                    let e_vec = mesh.verts[vb] - mesh.verts[va];
                    let e_len = e_vec.len();
                    if e_len <= 1e-12 {
                        continue;
                    }
                    let e_dir = e_vec / e_len;
                    let v_prev = f.verts[(i + k - 1) % k];
                    let v_next2 = f.verts[(i + 2) % k];
                    for leg in [mesh.verts[v_prev] - mesh.verts[va], mesh.verts[v_next2] - mesh.verts[vb]] {
                        let leg_len = leg.len();
                        if leg_len > 1e-12 {
                            let sin_a = e_dir.cross(leg / leg_len).len().clamp(1e-4, 1.0);
                            edge_legs.entry(ek).or_default().push((leg_len, sin_a));
                            let leg_dist = if is_percent {
                                leg_len * (width / 100.0)
                            } else {
                                width
                            };
                            face_edge_raw.entry((fi, ek)).or_default().push(leg_dist * sin_a);
                        }
                    }
                }
            }
            let per_edge: Vec<((usize, usize), f64)> = edges
                .iter()
                .map(|&(a, b)| {
                    let ek = edge_key(a, b);
                    let w = match edge_legs.get(&ek) {
                        Some(legs) if !legs.is_empty() => {
                            let sum: f64 = legs
                                .iter()
                                .map(|&(leg_len, sin_a)| {
                                    let leg_dist = if is_percent {
                                        leg_len * (width / 100.0)
                                    } else {
                                        width
                                    };
                                    leg_dist * sin_a
                                })
                                .sum();
                            sum / legs.len() as f64
                        }
                        _ => {
                            if is_percent {
                                (mesh.verts[a] - mesh.verts[b]).len() * width / 100.0
                            } else {
                                width
                            }
                        }
                    };
                    (ek, w)
                })
                .collect();
            let resolved = resolve_per_edge(per_edge, &mut mixed_derived, &mut derived_weights);
            if resolved > 1e-12 {
                let mut side_map: std::collections::HashMap<(usize, (usize, usize)), f64> =
                    std::collections::HashMap::new();
                let mut has_asym = false;
                for ((fi, ek), vals) in face_edge_raw {
                    let mean_side = vals.iter().sum::<f64>() / vals.len().max(1) as f64;
                    let base_edge_w = derived_weights
                        .as_ref()
                        .and_then(|m| m.get(&ek).copied())
                        .unwrap_or(1.0)
                        * resolved;
                    if (mean_side - base_edge_w).abs() > 1e-7 * (1.0 + resolved) {
                        has_asym = true;
                    }
                    let ew = edge_weights.and_then(|m| m.get(&ek).copied()).unwrap_or(1.0);
                    side_map.insert((fi, ek), (mean_side / resolved) * ew);
                }
                if has_asym {
                    mixed_derived = true;
                    face_edge_scales = Some(side_map);
                }
            }
            resolved
        }
        BevelAmountType::Width | BevelAmountType::Depth => {
            let mut edge_faces: std::collections::HashMap<(usize, usize), Vec<Vec3>> =
                std::collections::HashMap::new();
            for (fi, f) in mesh.faces.iter().enumerate() {
                let n = mesh.face_normal(fi);
                if n.len_sq() <= 1e-18 {
                    continue;
                }
                let k = f.verts.len();
                for i in 0..k {
                    edge_faces
                        .entry(edge_key(f.verts[i], f.verts[(i + 1) % k]))
                        .or_default()
                        .push(n);
                }
            }
            let is_depth = matches!(opts.amount_type, BevelAmountType::Depth);
            let per_edge: Vec<((usize, usize), f64)> = edges
                .iter()
                .map(|&(a, b)| {
                    let ek = edge_key(a, b);
                    let w = match edge_faces.get(&ek).map(|v| v.as_slice()) {
                        Some([n0, n1, ..]) => {
                            let theta = std::f64::consts::PI - n0.dot(*n1).clamp(-1.0, 1.0).acos();
                            let z = if is_depth {
                                (0.5 * theta).cos().abs()
                            } else {
                                (2.0 * (0.5 * theta).sin()).abs()
                            };
                            if z < 1e-5 { 0.01 * width } else { width / z }
                        }
                        _ => width,
                    };
                    (ek, w)
                })
                .collect();
            resolve_per_edge(per_edge, &mut mixed_derived, &mut derived_weights)
        }
    };
    if width <= 1e-7 {
        return Ok((mesh.clone(), None));
    }

    let join_warnings = |ws: Vec<String>| -> Option<String> {
        if ws.is_empty() {
            None
        } else {
            Some(ws.join("; "))
        }
    };

    // Audit A12: prism-exact paths are circular-profile only. A custom
    // curve or non-circular superellipse exponent first routes to the
    // general path (which honors both); if the general path cannot
    // handle this selection, fall back to the circular prism paths
    // below with a warning instead of failing the whole bevel.
    let finish_bevel_attrs = |out: &mut PolyMesh, preserve_src: bool| {
        if opts.mark_sharp {
            mark_bevel_boundary_sharp(out, mesh);
        }
        if opts.mark_seam {
            mark_bevel_boundary_seam(out, mesh);
        }
        if preserve_src
            && (!mesh.uv_layers.is_empty()
                || !mesh.color_layers.is_empty()
                || !mesh.sculpt_mask.is_empty()
                || !mesh.vertex_creases.is_empty()
                || !mesh.named_attributes.is_empty()
                || !mesh.sharp_faces.is_empty()
                || mesh.faces.iter().any(|f| {
                    !f.uvs.is_empty() || !f.colors.is_empty() || !f.corner_normals.is_empty()
                }))
        {
            let saved_mats: Vec<u16> = out.faces.iter().map(|f| f.mat_id).collect();
            let saved_sharp = out.sharp_edges.clone();
            let saved_seams = out.uv_seams.clone();
            let saved_tags: Vec<_> = out.faces.iter().map(|f| f.tags.clone()).collect();
            out.transfer_attributes_nearest_barycentric(mesh);
            for (fi, f) in out.faces.iter_mut().enumerate() {
                f.mat_id = saved_mats[fi];
                f.tags = saved_tags[fi].clone();
            }
            out.sharp_edges.extend(saved_sharp);
            out.uv_seams.extend(saved_seams);
        }
    };

    let circular_profile = profile_curve.is_none() && (opts.super_r - 2.0).abs() < 1e-12;
    if !circular_profile && !mixed_derived {
        let effective_weights = derived_weights.as_ref().or(edge_weights);
        match super::general::bevel_general_polyhedron_ex(
            mesh,
            &edges,
            BevelOptions {
                width,
                segments,
                ..opts
            },
            profile_curve,
            effective_weights,
            face_edge_scales.as_ref(),
            op_id,
        ) {
            Ok((mut out, clamped_w)) => {
                let before = crate::invariants::MeshInvariants::compute(mesh);
                let after = crate::invariants::MeshInvariants::compute(&out);
                if before.watertight
                    && before.non_manifold_edges == 0
                    && (!after.watertight || after.non_manifold_edges > 0)
                {
                    warnings.push(format!(
                        "bevel: custom profile via general path left an open surface ({} boundary, {} non-manifold edges); falling back to circular prism profile",
                        after.boundary_edges, after.non_manifold_edges
                    ));
                } else {
                    if let Some(w_used) = clamped_w {
                        warnings.push(format!(
                            "bevel: width={width} clamped to {w_used:.4} to fit edge geometry"
                        ));
                    }
                    finish_bevel_attrs(&mut out, true);
                    return Ok((out, join_warnings(warnings)));
                }
            }
            Err(e) => {
                warnings.push(format!(
                    "bevel: custom profile via general path failed ({e}); falling back to circular prism profile"
                ));
            }
        }
    }

    // Specialized exact path 1: Vertical edges of a Z-prism/box (with or without holes)
    if !mixed_derived && matches!(sel, EdgeSelector::Vertical) {
        if let Some((mut filleted, clamped_w)) = try_bevel_vertical_prism(mesh, width, segments, op_id)
        {
            if let Some(w_used) = clamped_w {
                warnings.push(format!(
                    "bevel: width={width} clamped to {w_used:.4} to fit edge geometry"
                ));
            }
            if opts.harden_normals {
                harden_prism_fillet_faces(mesh, &mut filleted);
            }
            if profile_curve.is_some() {
                warnings.push("bevel: custom profile curve ignored on prism-exact path (vertical selector keeps circular profile)".into());
            }
            if (opts.super_r - 2.0).abs() >= 1e-12 {
                warnings.push("bevel: superellipse profile exponent ignored on prism-exact path (vertical selector keeps circular profile)".into());
            }
            if edge_weights.is_some() {
                warnings.push("bevel: per-edge weights ignored on prism-exact path (vertical selector)".into());
            }
            finish_bevel_attrs(&mut filleted, true);
            return Ok((filleted, join_warnings(warnings)));
        }
    }

    // Specialized exact path 2: TopRim / BottomRim / OuterRim on a Z-prism/box/cylinder
    if !mixed_derived
        && matches!(
            sel,
            EdgeSelector::TopRim | EdgeSelector::BottomRim | EdgeSelector::OuterRim
        )
    {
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
            let base_material = mesh.faces[0].mat_id;
            if mesh.faces.iter().any(|face| face.mat_id != base_material) {
                beveled = boolean_op(mesh, &beveled, BoolOp::Intersect, None, op_id)?;
            } else if base_material != 0 {
                for face in &mut beveled.faces {
                    face.mat_id = base_material;
                }
            }
            if opts.harden_normals {
                for face in &mut beveled.faces {
                    if face.has_tag("bevel") {
                        face.add_tag("flat_shaded");
                    }
                }
            }
            if opts.material >= 0 {
                for face in &mut beveled.faces {
                    if face.has_tag("bevel") {
                        face.mat_id = opts.material as u16;
                    }
                }
            }
            if profile_curve.is_some() {
                warnings.push("bevel: custom profile curve ignored on prism-exact path (rim selector keeps circular profile)".into());
            }
            if (opts.super_r - 2.0).abs() >= 1e-12 {
                warnings.push("bevel: superellipse profile exponent ignored on prism-exact path (rim selector keeps circular profile)".into());
            }
            if edge_weights.is_some() {
                warnings.push("bevel: per-edge weights ignored on prism-exact path (rim selector)".into());
            }
            finish_bevel_attrs(&mut beveled, true);
            return Ok((beveled, join_warnings(warnings)));
        }
    }

    // General path: multi-segment superellipse-profile bevel of arbitrary
    // selected edges via vertex-split & corner bridging (kernel parity K2).
    // Supports Offset, Percent (including asymmetric leg lengths via face_edge_scales),
    // and Absolute amount modes.
    let effective_weights = derived_weights.as_ref().or(edge_weights);
    let (mut out, clamped_w) = super::general::bevel_general_polyhedron_ex(
        mesh,
        &edges,
        BevelOptions {
            width,
            segments,
            ..opts
        },
        profile_curve,
        effective_weights,
        face_edge_scales.as_ref(),
        op_id,
    )?;
    if let Some(w_used) = clamped_w {
        warnings.push(format!(
            "bevel: width={width} clamped to {w_used:.4} to fit edge geometry"
        ));
    }
    finish_bevel_attrs(&mut out, true);
    Ok((out, join_warnings(warnings)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::primitives::make_box;
    use crate::selector::EdgeSelector;

    fn opts(width: f64, amount_type: BevelAmountType) -> BevelOptions {
        BevelOptions {
            width,
            amount_type,
            ..Default::default()
        }
    }

    #[test]
    fn bevel_entry_points_reject_non_finite_width() {
        // Audit A11 regression: profile entry must go through the guarded
        // path, and vertex bevel must validate width/indices before its
        // tiny-width early return.
        let mesh = make_box(2.0, 2.0, 2.0, 1);
        assert!(bevel_edges_with_profile(&mesh, &EdgeSelector::All, f64::NAN, 2, 2.0, 1).is_err());
        assert!(crate::core::model::ops::bevel_vertices(&mesh, &[0], f64::NAN, 2, 2.0, 1).is_err());
        assert!(crate::core::model::ops::bevel_vertices(&mesh, &[999], -1.0, 2, 2.0, 1).is_err());
    }

    #[test]
    fn bevel_mark_sharp_marks_strip_boundary_edges() {
        // Audit A10 residual: BevelOptions had no mark_sharp; strip
        // boundary edges are now flagged in PolyMesh.sharp_edges
        // (E16) when requested, and only those edges.
        let mesh = make_box(2.0, 2.0, 2.0, 1);
        let plain = bevel_edges_ex(
            &mesh,
            &EdgeSelector::All,
            BevelOptions {
                width: 0.2,
                segments: 2,
                ..Default::default()
            },
            1,
        )
        .unwrap()
        .0;
        assert!(plain.sharp_edges.is_empty(), "mark_sharp off by default");
        let out = bevel_edges_ex(
            &mesh,
            &EdgeSelector::All,
            BevelOptions {
                width: 0.2,
                segments: 2,
                mark_sharp: true,
                ..Default::default()
            },
            1,
        )
        .unwrap()
        .0;
        assert!(!out.sharp_edges.is_empty(), "strip boundaries marked sharp");
        // Every sharp edge separates a bevel strip face from an original face.
        let mut edge_faces: std::collections::HashMap<(usize, usize), Vec<usize>> =
            std::collections::HashMap::new();
        for (fi, f) in out.faces.iter().enumerate() {
            for i in 0..f.verts.len() {
                let a = f.verts[i];
                let b = f.verts[(i + 1) % f.verts.len()];
                edge_faces
                    .entry(crate::mesh::edge_key(a, b))
                    .or_default()
                    .push(fi);
            }
        }
        for e in &out.sharp_edges {
            let fs = &edge_faces[e];
            assert_eq!(fs.len(), 2, "sharp edge {e:?} has two incident faces");
            let tagged: Vec<bool> = fs
                .iter()
                .map(|&fi| {
                    out.faces[fi].has_tag("bevel") || out.faces[fi].has_tag("bevel_corner")
                })
                .collect();
            assert_ne!(tagged[0], tagged[1], "sharp edge {e:?} separates strip from original");
        }
    }

    #[test]
    fn bevel_vertical_selector_falls_back_when_general_profile_fails() {
        // Audit A12: non-circular profiles route to the general path
        // first; vertical-only subsets on a box cannot be beveled by
        // the general path (open surface), so the bevel must fall back
        // to the circular prism profile WITH a warning instead of
        // silently ignoring the requested profile or erroring out.
        let mesh = make_box(2.0, 2.0, 2.0, 1);
        let circ = bevel_edges_ex(
            &mesh,
            &EdgeSelector::Vertical,
            BevelOptions {
                width: 0.15,
                segments: 4,
                super_r: 2.0,
                ..Default::default()
            },
            1,
        )
        .unwrap()
        .0;
        let (boxy, warn) = bevel_edges_ex(
            &mesh,
            &EdgeSelector::Vertical,
            BevelOptions {
                width: 0.15,
                segments: 4,
                super_r: 4.0,
                ..Default::default()
            },
            1,
        )
        .unwrap();
        assert_eq!(boxy.verts.len(), circ.verts.len(), "fallback keeps the prism result");
        assert!(
            warn.as_deref().unwrap_or("").contains("falling back"),
            "fallback must be reported, got: {warn:?}"
        );
    }

    #[test]
    fn bevel_rim_selector_honors_custom_curve() {
        // Audit A12: rim prism path ignored custom profile curves
        // (warning only). Curves must shape the bevel via the general path.
        let mesh = make_box(2.0, 2.0, 2.0, 1);
        let opts = BevelOptions {
            width: 0.3,
            segments: 4,
            ..Default::default()
        };
        let curve = [[1.0, 0.0], [0.85, 0.45], [0.45, 0.85], [0.0, 1.0]];
        let (curved, warn) =
            bevel_edges_with_curve_profile(&mesh, &EdgeSelector::TopRim, opts, &curve, 1).unwrap();
        assert!(
            !warn.as_deref().unwrap_or("").contains("ignored"),
            "custom curve must not be ignored: {warn:?}"
        );
        let (circ, _) = bevel_edges_ex(&mesh, &EdgeSelector::TopRim, opts, 1).unwrap();
        let differs = curved
            .verts
            .iter()
            .any(|v| circ.verts.iter().all(|c| (*v - *c).len() > 1e-6));
        assert!(differs, "custom curve must shape the rim bevel differently from circular");
    }

    #[test]
    fn bevel_strip_material_option() {
        // Audit A10: bevel strips always carried material slot 0; the
        // material option must assign strips (default -1 = inherit the
        // first incident face's material).
        let mut mesh = make_box(2.0, 2.0, 2.0, 1);
        while mesh.materials.len() < 8 {
            mesh.materials.push(crate::mesh::Material::default());
        }
        mesh.faces[0].mat_id = 3;
        let plain = bevel_edges_ex(
            &mesh,
            &EdgeSelector::All,
            BevelOptions {
                width: 0.2,
                segments: 2,
                ..Default::default()
            },
            1,
        )
        .unwrap()
        .0;
        assert!(
            plain.faces.iter().filter(|f| f.has_tag("bevel")).all(|f| f.mat_id == 0 || f.mat_id == 3),
            "default strips inherit incident face materials, never a fixed slot"
        );
        assert!(
            plain.faces.iter().filter(|f| f.has_tag("bevel")).any(|f| f.mat_id == 3),
            "strips on face 0 edges inherit its material 3"
        );
        let assigned = bevel_edges_ex(
            &mesh,
            &EdgeSelector::All,
            BevelOptions {
                width: 0.2,
                segments: 2,
                material: 7,
                ..Default::default()
            },
            1,
        )
        .unwrap()
        .0;
        assert!(
            assigned.faces.iter().filter(|f| f.has_tag("bevel")).all(|f| f.mat_id == 7),
            "material=7 must assign every bevel strip"
        );
    }

    #[test]
    fn bevel_harden_normals_vertical_and_rim_prism() {
        // Blender `harden_normals` on prism-exact paths: fillet faces
        // shade flat; caps/walls (original normals) stay smooth.
        let mut mesh = make_box(2.0, 2.0, 2.0, 1);
        mesh.smooth_angle_deg = Some(180.0);
        let harden_opts = BevelOptions {
            width: 0.25,
            segments: 4,
            harden_normals: true,
            ..Default::default()
        };
        let (vert_out, _) = bevel_edges_ex(&mesh, &EdgeSelector::Vertical, harden_opts, 1).unwrap();
        let (vert_plain, _) = bevel_edges_ex(&mesh, &EdgeSelector::Vertical, opts(0.25, BevelAmountType::Offset), 1).unwrap();
        assert!(vert_out.faces.iter().any(|f| f.has_tag("flat_shaded")), "vertical fillets hardened by geometric detection");
        assert!(!vert_plain.faces.iter().any(|f| f.has_tag("flat_shaded")), "unhardened vertical bevel has no flat faces");
        // Caps (normal +/-Z) keep original normals: never flat_shaded.
        for (fi, f) in vert_out.faces.iter().enumerate() {
            if vert_out.face_normal(fi).z.abs() > 0.99 {
                assert!(!f.has_tag("flat_shaded"), "cap face {fi} must stay smooth");
            }
        }
        let cn = vert_out.compute_corner_normals();
        for (fi, f) in vert_out.faces.iter().enumerate() {
            if f.has_tag("flat_shaded") {
                let fn0 = vert_out.face_normal(fi);
                assert!(cn[fi].iter().all(|c| (*c - fn0).len() < 1e-12), "hardened face {fi} corners flat");
            }
        }
        // Rim path: bevel-tagged strip faces get hardened.
        let (rim_out, _) = bevel_edges_ex(&mesh, &EdgeSelector::TopRim, harden_opts, 1).unwrap();
        assert!(rim_out.faces.iter().any(|f| f.has_tag("bevel") && f.has_tag("flat_shaded")), "rim strips hardened");
    }

    #[test]
    fn bevel_weighted_uniform_half_matches_half_width() {
        // Blender bevel weights: uniform 0.5 at width 0.1 == width 0.05.
        let mesh = make_box(2.0, 2.0, 2.0, 1);
        let edges = crate::core::attributes::mesh_edge_list(&mesh);
        let weights: Vec<(usize, usize, f64)> = edges.iter().map(|&(a, b)| (a, b, 0.5)).collect();
        let opts = BevelOptions { width: 0.1, segments: 2, ..Default::default() };
        let (weighted, _) = bevel_edges_weighted(&mesh, &EdgeSelector::All, opts, &weights, 1).unwrap();
        let (plain, _) = bevel_edges_ex(&mesh, &EdgeSelector::All, BevelOptions { width: 0.05, segments: 2, ..Default::default() }, 1).unwrap();
        assert_eq!(weighted.verts.len(), plain.verts.len());
        for (a, b) in weighted.verts.iter().zip(&plain.verts) {
            assert!((*a - *b).len() < 1e-12, "uniform-half weighted must equal half-width: {a:?} vs {b:?}");
        }
        // Validation: degenerate edge and non-finite weight rejected.
        assert!(bevel_edges_weighted(&mesh, &EdgeSelector::All, BevelOptions::default(), &[(0, 0, 1.0)], 1).is_err());
        assert!(bevel_edges_weighted(&mesh, &EdgeSelector::All, BevelOptions::default(), &[(0, 1, f64::NAN)], 1).is_err());
    }

    #[test]
    fn bevel_percent_and_absolute_resolve_on_prism() {
        // Kernel parity K2: box vertical edges all length 2, so
        // Percent(25) must equal Offset(0.5) on the prism-exact path.
        let mesh = make_box(2.0, 2.0, 2.0, 1);
        let (pct, _) = bevel_edges_ex(&mesh, &EdgeSelector::Vertical, opts(25.0, BevelAmountType::Percent), 1).unwrap();
        let (off, _) = bevel_edges_ex(&mesh, &EdgeSelector::Vertical, opts(0.5, BevelAmountType::Offset), 1).unwrap();
        assert_eq!(pct.verts.len(), off.verts.len());
        for (a, b) in pct.verts.iter().zip(&off.verts) {
            assert!((*a - *b).len() < 1e-12, "Percent(25) on len-2 edges must equal Offset(0.5)");
        }
        // Absolute on the same prism selection resolves to the amount itself.
        let (abs, _) = bevel_edges_ex(&mesh, &EdgeSelector::Vertical, opts(0.5, BevelAmountType::Absolute), 1).unwrap();
        assert_eq!(abs.verts.len(), off.verts.len());
        for (a, b) in abs.verts.iter().zip(&off.verts) {
            assert!((*a - *b).len() < 1e-12, "Absolute(0.5) on prism must equal Offset(0.5)");
        }
    }

    #[test]
    fn bevel_percent_mixed_lengths_and_general_path_work() {
        // Box 2x3x4: TopRim edges have mixed lengths 2 and 3 -> Percent(10%)
        // resolves per-edge widths 0.2 and 0.3 via weighted general bevel!
        let mesh = make_box(2.0, 3.0, 4.0, 1);
        let (mixed, _) = bevel_edges_ex(&mesh, &EdgeSelector::TopRim, opts(10.0, BevelAmountType::Percent), 1)
            .expect("mixed-length Percent must resolve via weighted general bevel");
        let minv = crate::invariants::MeshInvariants::compute(&mixed);
        assert!(minv.watertight && minv.non_manifold_edges == 0, "mixed Percent watertight: {minv:?}");
        assert!(minv.volume.abs() < 24.0 && minv.volume.abs() > 20.0, "volume reduced cleanly: {}", minv.volume);

        // General path (All selector) on uniform 2x2x2 cube:
        // Percent(10%) == Offset(0.2) and Absolute(0.2) == Offset(0.2).
        let cube = make_box(2.0, 2.0, 2.0, 1);
        let (ref_off, _) = bevel_edges_ex(&cube, &EdgeSelector::All, opts(0.2, BevelAmountType::Offset), 1).unwrap();
        let (gen_pct, _) = bevel_edges_ex(&cube, &EdgeSelector::All, opts(10.0, BevelAmountType::Percent), 1).unwrap();
        let (gen_abs, _) = bevel_edges_ex(&cube, &EdgeSelector::All, opts(0.2, BevelAmountType::Absolute), 1).unwrap();
        assert_eq!(gen_pct.verts.len(), ref_off.verts.len());
        assert_eq!(gen_abs.verts.len(), ref_off.verts.len());
        for (a, b) in gen_pct.verts.iter().zip(&ref_off.verts) {
            assert!((*a - *b).len() < 1e-12, "general Percent(10) on len-2 cube must equal Offset(0.2)");
        }
        for (a, b) in gen_abs.verts.iter().zip(&ref_off.verts) {
            assert!((*a - *b).len() < 1e-12, "general Absolute(0.2) on cube must equal Offset(0.2)");
        }
    }

    #[test]
    fn bevel_percent_and_absolute_use_leg_slide_on_slanted_prism() {
        // 45-degree slanted prism: base is a parallelogram with acute angle 45 deg
        // (adjacent leg edges have sin(45 deg) = 1/sqrt(2) relative to vertical? No:
        // top/bottom slanted edges make 45 deg with vertical edges? No, base edges
        // (0,0)->(2,0) and (0,0)->(sqrt(2), sqrt(2)) make 45 deg at vertex 0).
        // Beveling vertical edge (0-4) slides along the two horizontal legs at 90 deg,
        // whereas beveling a 45-deg edge or a sheared prism tests non-90 deg leg-slide.
        // Build a sheared Z-prism where vertical edges are tilted 45 deg in X:
        // top face shifted by +2 in X, height 2 (edge length sqrt(8), angle with X-axis 45 deg).
        let mut prism = make_box(2.0, 2.0, 2.0, 1);
        for v in &mut prism.verts {
            if v.z > 0.0 {
                v.x += 2.0;
            }
        }
        // Bevel All with Absolute(0.4): because front/back faces have 45-deg corners
        // (sin(45 deg) = 1/sqrt(2)), leg-slide perpendicular offset < 0.4!
        let (abs_out, _) = bevel_edges_ex(&prism, &EdgeSelector::All, opts(0.4, BevelAmountType::Absolute), 1).unwrap();
        let (off_out, _) = bevel_edges_ex(&prism, &EdgeSelector::All, opts(0.4, BevelAmountType::Offset), 1).unwrap();
        let inv_abs = crate::invariants::MeshInvariants::compute(&abs_out);
        assert!(inv_abs.watertight && inv_abs.non_manifold_edges == 0);
        // On a 45-deg sheared prism, Absolute leg-slide removes less corner volume than Offset(0.4).
        assert!(
            inv_abs.volume.abs() > crate::invariants::MeshInvariants::compute(&off_out).volume.abs() + 0.05,
            "Absolute leg-slide on 45-deg prism must differ from perpendicular Offset"
        );
    }

    #[test]
    fn bevel_top_rim_multi_seg_on_boolean_cylinder_housing_stays_watertight() {
        let mut s = crate::core::Scene::new();
        crate::lang::eval_script(
            &mut s,
            crate::lang::Dialect::Pipe,
            r#"
flange = cyl(0.60, 0.12, segs=36, z0=0.0)
boss = cyl(0.32, 0.42, segs=32, z0=0.10)
bolt = cyl(0.045, 0.20, segs=16, z0=-0.04)
bolts = bolt | radial(6, r=0.46, axis=z)
housing = flange
    | add(boss)
    | cut(cyl(0.18, 0.65, segs=32, z0=-0.05))
    | cut(bolts)
    | bevel(top_rim, 0.02, segs=2)
"#,
        )
        .expect("multi-segment top_rim bevel on boolean housing must remain watertight");
        let inv = crate::invariants::MeshInvariants::compute(s.get_part("housing").unwrap());
        assert!(inv.watertight && inv.non_manifold_edges == 0 && inv.boundary_edges == 0);
    }

    #[test]
    fn bevel_high_segments_mark_seam_spread_and_asymmetric_legs() {
        let cube = make_box(2.0, 2.0, 2.0, 1);
        // Audit A12: segments > 8 (e.g. 12) works without clamping to 8.
        let (hi, warn) = bevel_edges_ex(
            &cube,
            &EdgeSelector::All,
            BevelOptions {
                width: 0.2,
                segments: 12,
                mark_seam: true,
                ..Default::default()
            },
            1,
        )
        .unwrap();
        assert!(warn.is_none(), "segments=12 must not clamp/warn: {warn:?}");
        assert!(hi.faces.len() > 200);
        // Audit A10: mark_seam populates uv_seams along bevel strip boundaries.
        assert!(!hi.uv_seams.is_empty(), "mark_seam must populate PolyMesh::uv_seams");

        // Audit A10: spread pushes corner miter offsets cleanly.
        let (base_bev, _) = bevel_edges_ex(
            &cube,
            &EdgeSelector::All,
            BevelOptions { width: 0.2, segments: 2, miter_outer: BevelMiter::Patch, ..Default::default() },
            1,
        )
        .unwrap();
        let (spread_bev, _) = bevel_edges_ex(
            &cube,
            &EdgeSelector::All,
            BevelOptions { width: 0.2, segments: 2, miter_outer: BevelMiter::Patch, spread: 0.5, ..Default::default() },
            1,
        )
        .unwrap();
        assert!(
            spread_bev.verts.iter().zip(&base_bev.verts).any(|(a, b)| (*a - *b).len() > 1e-6),
            "spread > 0 must change miter corner positions"
        );
    }
}
