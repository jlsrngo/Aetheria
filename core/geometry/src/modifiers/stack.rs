//! Modifier stack evaluation dispatch.
use crate::core::boolean::{boolean_op_opts, BoolOp, BoolOptions, BoolSolver};
use crate::core::deform::{
    deform_curve_ex, deform_lattice, deform_simple_opts, solidify_mesh_ex, symmetrize_mesh,
    SimpleDeformOptions,
};
use crate::core::math::Vec3;
use crate::core::ops::{
    array_fit_curve, array_fit_length, array_linear, bevel_edges_ex, bevel_vertices,
    dissolve_limited, mark_bevel_boundary_sharp, mirror_mesh, subsurf_catmull_clark_ex,
    try_subsurf_with_options, unsubdivide_faces, BevelAmountType, BevelOptions,
    DissolveLimitedOptions, SubsurfOptions,
};
use crate::core::repair::repair_topology;
use crate::core::model::attributes::{AttributeDomain, AttributeStorage};
use crate::core::selector::{EdgeSelector, FaceSelector};
use crate::core::PolyMesh;
use serde::{Deserialize, Serialize};

use super::deform_apply::*;
use super::topology_apply::*;
use super::transfer_apply::*;
use super::types::{DecimateMode, EvaluatedMesh, ModifierEntry, ModifierKind};
use crate::core::shaping::dyntopo::{dyntopo_retessellate_local, DyntopoSettings};

/// Ordered non-destructive modifier stack evaluated cleanly against any base [`PolyMesh`].
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModifierStack {
    pub modifiers: Vec<ModifierEntry>,
}

/// Merges authoring per-edge crease weights (GEO-02) into a clone of `mesh`.
/// Returns `None` when there is nothing to merge (caller uses the mesh as-is).
/// Adaptive render tessellation (GEO-02): retessellate toward a target edge
/// length derived from the effective subdivision levels, using dyntopo's
/// local split/collapse over the whole mesh. Deviation from Blender: true
/// adaptive subdivision is screen-space dicing at render time; this stack
/// has no camera, so density adapts by world-space edge length instead.
fn adaptive_retessellate(
    mesh: &PolyMesh,
    levels: u8,
    dicing_rate: f64,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if !dicing_rate.is_finite() || dicing_rate <= 0.0 {
        return Err(format!(
            "[CHECK] subsurf adaptive: dicing_rate must be finite and > 0 (got {dicing_rate})"
        ));
    }
    let diag = mesh.aabb().size().len();
    if !(diag > 0.0) || !diag.is_finite() {
        return Ok(mesh.clone());
    }
    // Curvature & dicing-rate scaled edge target (`C9`): lower dicing_rate = denser mesh.
    let target = (diag / ((1usize << (levels.min(8) as usize)) as f64 * 4.0)) * dicing_rate;
    let settings = DyntopoSettings {
        max_edge_length: target,
        voxel_size: target,
    };
    let center = mesh.aabb().center();
    let mut out = dyntopo_retessellate_local(mesh, center, diag, &settings, op_id)?.0;
    if crate::core::model::attribute_transfer::mesh_has_transferable_attrs(mesh, true) {
        out.transfer_attributes_nearest_barycentric(mesh);
    }
    Ok(out)
}

fn with_authoring_creases(
    mesh: &PolyMesh,
    creases: &[(usize, usize, f32)],
    vertex_creases: &[(usize, f32)],
) -> Result<Option<PolyMesh>, String> {
    if creases.is_empty() && vertex_creases.is_empty() {
        return Ok(None);
    }
    let mut out = mesh.clone();
    for &(va, vb, w) in creases {
        if va >= out.verts.len() || vb >= out.verts.len() {
            return Err(format!(
                "[CHECK] subsurf creases: vertex index ({va}, {vb}) out of range for {} verts",
                out.verts.len()
            ));
        }
        out.set_edge_crease(va, vb, w);
    }
    for &(vi, w) in vertex_creases {
        if vi >= out.verts.len() {
            return Err(format!(
                "[CHECK] subsurf vertex_creases: vertex index {vi} out of range for {} verts",
                out.verts.len()
            ));
        }
        out.set_vertex_crease(vi, w);
    }
    Ok(Some(out))
}

fn apply_deform_simple(
    cur: &PolyMesh,
    kind: &crate::modifiers::SimpleDeformKind,
    amount: f64,
    axis: char,
    opts: &SimpleDeformOptions,
    vweights: Option<&[f64]>,
    op_id: u32,
) -> Result<PolyMesh, String> {
    let (mode_str, angle, factor) = match kind {
        crate::modifiers::SimpleDeformKind::Bend => ("bend", amount, 0.0),
        crate::modifiers::SimpleDeformKind::Twist => ("twist", amount, 0.0),
        crate::modifiers::SimpleDeformKind::Taper => ("taper", 0.0, amount),
        crate::modifiers::SimpleDeformKind::Stretch => ("stretch", 0.0, amount),
    };
    let mut out = deform_simple_opts(cur, mode_str, axis, angle, factor, 6, opts, op_id)?;
    if let Some(vw) = vweights {
        for (i, v) in out.verts.iter_mut().enumerate() {
            let w = vw.get(i).copied().unwrap_or(1.0).clamp(0.0, 1.0);
            *v = cur.verts[i] + (*v - cur.verts[i]) * w;
        }
    }
    Ok(out)
}

fn resolve_vertex_group_weights(
    cur: &PolyMesh,
    attributes: &crate::core::model::attributes::GeometryAttributes,
    vgroup: Option<&str>,
) -> Option<Vec<f64>> {
    let name = vgroup?;
    let attr = attributes
        .get(name)
        .or_else(|| cur.named_attributes.get(name))?;
    if attr.domain != AttributeDomain::Point {
        return None;
    }
    match &attr.storage {
        AttributeStorage::Float(v) if v.len() == cur.verts.len() => Some(v.clone()),
        AttributeStorage::Single(inner) => match &**inner {
            AttributeStorage::Float(v) if v.len() == 1 => Some(vec![v[0]; cur.verts.len()]),
            _ => None,
        },
        _ => None,
    }
}

/// Blender Build modifier semantics (GEO-07): reveal the first
/// `ceil(factor * n)` faces ordered by centroid distance from the mesh
/// AABB center (ties by face index), with vertices compactly remapped.
/// `factor >= 1` (or non-finite) returns the mesh unchanged; `factor <= 0`
/// reveals nothing.
fn apply_build_reveal(mesh: &PolyMesh, factor: f64, _op_id: u32) -> PolyMesh {
    if mesh.faces.is_empty() || !factor.is_finite() || factor >= 1.0 {
        return mesh.clone();
    }
    if factor <= 0.0 {
        let mut out = mesh.clone();
        out.faces.clear();
        return out;
    }
    let center = mesh.aabb().center();
    let mut order: Vec<usize> = (0..mesh.faces.len()).collect();
    let dist = |fi: usize, mesh: &PolyMesh| -> f64 {
        let f = &mesh.faces[fi];
        let c = f
            .verts
            .iter()
            .map(|&vi| mesh.verts[vi])
            .fold(Vec3::ZERO, |acc, v| acc + v)
            * (1.0 / f.verts.len().max(1) as f64);
        (c - center).len()
    };
    order.sort_by(|&x, &y| {
        dist(x, mesh)
            .partial_cmp(&dist(y, mesh))
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| x.cmp(&y))
    });
    let keep_count = ((factor * mesh.faces.len() as f64).ceil() as usize).clamp(1, mesh.faces.len());
    let kept: std::collections::BTreeSet<usize> = order[..keep_count].iter().copied().collect();

    let skin_aligned = !mesh.skin_vertices.is_empty() && mesh.skin_vertices.len() == mesh.verts.len();
    let mut out = mesh.clone();
    out.verts.clear();
    out.faces.clear();
    if skin_aligned {
        out.skin_vertices.clear();
    }
    out.edge_creases.clear();
    let mut remap: Vec<Option<usize>> = vec![None; mesh.verts.len()];
    for (fi, face) in mesh.faces.iter().enumerate() {
        if !kept.contains(&fi) {
            continue;
        }
        let mut nf = face.clone();
        for vi in &mut nf.verts {
            let mapped = match remap[*vi] {
                Some(id) => id,
                None => {
                    let id = out.verts.len();
                    out.verts.push(mesh.verts[*vi]);
                    if skin_aligned {
                        out.skin_vertices.push(mesh.skin_vertices[*vi]);
                    }
                    remap[*vi] = Some(id);
                    id
                }
            };
            *vi = mapped;
        }
        out.faces.push(nf);
    }
    for ((a, b), w) in &mesh.edge_creases {
        if let (Some(na), Some(nb)) = (remap[*a], remap[*b]) {
            out.edge_creases.insert((na.min(nb), na.max(nb)), *w);
        }
    }
    out
}

impl ModifierStack {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, id: impl Into<String>, kind: ModifierKind) {
        self.modifiers.push(ModifierEntry {
            id: id.into(),
            enabled: true,
            kind,
        });
    }

    pub fn set_enabled(&mut self, id: &str, enabled: bool) -> bool {
        if let Some(m) = self.modifiers.iter_mut().find(|m| m.id == id) {
            m.enabled = enabled;
            true
        } else {
            false
        }
    }

    /// Evaluates every enabled modifier sequentially without mutating `base`.
    pub fn evaluate(&self, base: &PolyMesh, base_op_id: u32) -> Result<PolyMesh, String> {
        Ok(self
            .evaluate_evaluated(EvaluatedMesh::from_mesh(base.clone()), base_op_id)?
            .mesh)
    }

    /// Evaluates over an [`EvaluatedMesh`] (parity G35): attributes, corner
    /// custom normals, and multires displacement layers flow through the
    /// stack. After each step, custom data that no longer validates is
    /// dropped: corner normals whose length mismatches the new corner count,
    /// and multires layers when a non-Subsurf/Multires modifier changes the
    /// vertex count.
    pub fn evaluate_evaluated(
        &self,
        base: EvaluatedMesh,
        base_op_id: u32,
    ) -> Result<EvaluatedMesh, String> {
        self.evaluate_evaluated_impl(base, base_op_id, false)
    }

    /// Like [`Self::evaluate_evaluated`] but honors per-modifier render-only
    /// levels (Subsurf `render_levels`, GEO-02).
    pub fn evaluate_for_render(
        &self,
        base: EvaluatedMesh,
        base_op_id: u32,
    ) -> Result<EvaluatedMesh, String> {
        self.evaluate_evaluated_impl(base, base_op_id, true)
    }

    /// Evaluates every enabled modifier for final render (see
    /// [`Self::evaluate_for_render`]) without mutating `base`.
    pub fn evaluate_render(&self, base: &PolyMesh, base_op_id: u32) -> Result<PolyMesh, String> {
        Ok(self
            .evaluate_for_render(EvaluatedMesh::from_mesh(base.clone()), base_op_id)?
            .mesh)
    }

    fn evaluate_evaluated_impl(
        &self,
        base: EvaluatedMesh,
        base_op_id: u32,
        is_render: bool,
    ) -> Result<EvaluatedMesh, String> {
        let EvaluatedMesh {
            mesh: mut cur,
            attributes,
            mut corner_custom_normals,
            mut multires_layers,
        } = base;
        // Rest shape for CorrectiveSmooth entries without an explicit rest mesh
        // (Blender ORCO rest source): the undeformed mesh entering the stack.
        let stack_base_verts: Vec<Vec3> = if self.modifiers.iter().any(|entry| {
            matches!(
                &entry.kind,
                ModifierKind::CorrectiveSmooth { rest: None, .. }
                    | ModifierKind::LaplacianDeform { rest: None, .. }
            )
        }) {
            cur.verts.clone()
        } else {
            Vec::new()
        };
        for (idx, entry) in self.modifiers.iter().enumerate() {
            if !entry.enabled {
                continue;
            }
            let op_id = base_op_id.saturating_add((idx as u32) + 1);
            let verts_before = cur.verts.len();
            cur = match &entry.kind {
                ModifierKind::Mirror { axis } => mirror_mesh(&cur, axis.as_char(), true, op_id)?,
                ModifierKind::Subsurf {
                    levels,
                    crease_sharp,
                    creases,
                    render_levels,
                    adaptive,
                    subdivision_type,
                    use_limit_surface,
                    use_creases,
                    boundary_smooth,
                    uv_smooth,
                    quality,
                    vertex_creases,
                    dicing_rate,
                } => {
                    let lvl = if is_render { render_levels.unwrap_or(*levels) } else { *levels };
                    let merged = with_authoring_creases(&cur, creases, vertex_creases)?;
                    let src = merged.as_ref().unwrap_or(&cur);
                    let opts = SubsurfOptions {
                        subdivision_type: *subdivision_type,
                        levels: lvl as usize,
                        quality: *quality as usize,
                        use_creases: *use_creases,
                        use_limit_surface: *use_limit_surface,
                        boundary_smooth: *boundary_smooth,
                        uv_smooth: *uv_smooth,
                        auto_crease_deg: crease_sharp.then_some(55.0),
                    };
                    let mut result = try_subsurf_with_options(src, &opts, op_id)?;
                    if is_render && *adaptive && lvl > 0 {
                        result = adaptive_retessellate(&result, lvl, *dicing_rate, op_id)?;
                    }
                    result
                }
                ModifierKind::SubsurfLimit {
                    levels,
                    crease_sharp,
                    use_limit_surface,
                    creases,
                    render_levels,
                    adaptive,
                } => {
                    let lvl = if is_render { render_levels.unwrap_or(*levels) } else { *levels };
                    let merged = with_authoring_creases(&cur, creases, &[])?;
                    let src = merged.as_ref().unwrap_or(&cur);
                    let mut result = subsurf_catmull_clark_ex(
                        src,
                        lvl.clamp(0, 6) as usize,
                        crease_sharp.then_some(55.0),
                        *use_limit_surface,
                        op_id,
                    );
                    if is_render && *adaptive && lvl > 0 {
                        result = adaptive_retessellate(&result, lvl, 1.0, op_id)?;
                    }
                    result
                }
                ModifierKind::Bevel {
                    width,
                    segments,
                    selector,
                    super_r,
                    miter_outer,
                    miter_inner,
                    clamp_overlap,
                    vertex_only,
                    amount_type,
                    harden_normals,
                    loop_slide,
                    material,
                    mark_sharp,
                    mark_seam,
                    spread,
                } => {
                    let amount_type = match amount_type.trim().to_ascii_lowercase().as_str() {
                        "offset" => BevelAmountType::Offset,
                        "width" => BevelAmountType::Width,
                        "depth" => BevelAmountType::Depth,
                        "percent" => BevelAmountType::Percent,
                        "absolute" => BevelAmountType::Absolute,
                        other => {
                            return Err(format!(
                                "[CHECK] bevel modifier: unknown amount_type '{other}' (expected offset/width/depth/percent/absolute)"
                            ))
                        }
                    };
                    // Audit A12: segments were silently clamped 1..=8 here,
                    // masking the kernel clamp reporting. The stack has
                    // no warning channel (evaluate returns a bare mesh),
                    // so out-of-range segments error explicitly instead
                    // of dropping the kernel clamp warning tuple tail.
                    // Direct kernel callers keep the clamp+warning APIs.
                    if *segments == 0 {
                        return Err("[CHECK] bevel modifier: segments must be at least 1".into());
                    }
                    if *segments > 128 {
                        return Err(format!(
                            "[CHECK] bevel modifier: segments {} exceeds kernel maximum 128 (supported range 1..=128)",
                            *segments
                        ));
                    }
                    let segs = *segments;
                    if *vertex_only {
                        let all_verts: Vec<usize> = (0..cur.verts.len()).collect();
                        let mut out = bevel_vertices(&cur, &all_verts, *width, segs, *super_r, op_id)?;
                        if *mark_sharp {
                            mark_bevel_boundary_sharp(&mut out, &cur);
                        }
                        out
                    } else {
                        let sel = match selector.trim().to_ascii_lowercase().as_str() {
                            "top_rim" => EdgeSelector::TopRim,
                            "bottom_rim" => EdgeSelector::BottomRim,
                            "outer_rim" => EdgeSelector::OuterRim,
                            "vertical" => EdgeSelector::Vertical,
                            "sharp" => EdgeSelector::Sharp { min_deg: 35.0 },
                            _ => EdgeSelector::All,
                        };
                        bevel_edges_ex(
                            &cur,
                            &sel,
                            BevelOptions {
                                width: *width,
                                segments: segs,
                                super_r: *super_r,
                                miter_outer: *miter_outer,
                                miter_inner: *miter_inner,
                                clamp_overlap: *clamp_overlap,
                                amount_type,
                                harden_normals: *harden_normals,
                                loop_slide: *loop_slide,
                                material: *material,
                                mark_sharp: *mark_sharp,
                                mark_seam: *mark_seam,
                                spread: *spread,
                            },
                            op_id,
                        )?
                        .0
                    }
                }
                ModifierKind::Solidify {
                    thickness,
                    offset,
                    open_top,
                    even_thickness,
                    rim_crease,
                } => solidify_mesh_ex(
                    &cur,
                    *thickness,
                    *offset,
                    *open_top,
                    *even_thickness,
                    *rim_crease,
                    op_id,
                )?,
                ModifierKind::DeformSimple {
                    kind,
                    amount,
                    axis,
                    origin,
                    limits,
                    lock_axes,
                    vgroup,
                    amount_is_radians,
                } => {
                    let vw = resolve_vertex_group_weights(&cur, &attributes, vgroup.as_deref());
                    let opts = SimpleDeformOptions {
                        origin: origin.map(|o| Vec3::new(o[0], o[1], o[2])),
                        limits: *limits,
                        lock_axes: *lock_axes,
                        amount_is_radians: *amount_is_radians,
                        allow_negative_scale: true,
                    };
                    apply_deform_simple(&cur, kind, *amount, *axis, &opts, vw.as_deref(), op_id)?
                }
                ModifierKind::Repair { weld_eps } => {
                    let (repaired, _rep) = repair_topology(&cur, *weld_eps, 0.02, true, op_id);
                    repaired
                }
                ModifierKind::Array {
                    count,
                    step,
                    union_all,
                    fit_length,
                    curve_points,
                    curve_closed,
                    relative_scale,
                } => {
                    let mut eff_step = Vec3::new(step[0], step[1], step[2]);
                    if let Some(rel) = relative_scale {
                        let size = cur.aabb().size();
                        eff_step.x += rel[0] * size.x;
                        eff_step.y += rel[1] * size.y;
                        eff_step.z += rel[2] * size.z;
                    }
                    if curve_points.len() >= 2 {
                        let pts: Vec<Vec3> = curve_points
                            .iter()
                            .map(|p| Vec3::new(p[0], p[1], p[2]))
                            .collect();
                        array_fit_curve(&cur, &pts, *curve_closed, eff_step, *union_all, op_id)?
                    } else if let Some(fit_len) = fit_length {
                        array_fit_length(&cur, *fit_len, eff_step, *union_all, op_id)?
                    } else {
                        array_linear(&cur, *count, eff_step, *union_all, op_id)?
                    }
                }
                ModifierKind::Lattice {
                    corners,
                    resolution,
                    points,
                    interpolation,
                    strength,
                    vgroup,
                } => {
                    if !strength.is_finite() || *strength < 0.0 || *strength > 1.0 {
                        return Err(format!(
                            "[CHECK] lattice modifier: strength {strength} must be finite and within 0..=1"
                        ));
                    }
                    let vw = resolve_vertex_group_weights(&cur, &attributes, vgroup.as_deref());
                    let blend = |orig: &PolyMesh, deformed: PolyMesh| -> PolyMesh {
                        if *strength >= 1.0 && vw.is_none() {
                            deformed
                        } else {
                            let mut out = deformed;
                            for (i, (v, o)) in
                                out.verts.iter_mut().zip(orig.verts.iter()).enumerate()
                            {
                                let vg = vw
                                    .as_ref()
                                    .and_then(|w| w.get(i).copied())
                                    .unwrap_or(1.0)
                                    .clamp(0.0, 1.0);
                                let fac = (*strength * vg).clamp(0.0, 1.0);
                                *v = *o + (*v - *o) * fac;
                            }
                            out
                        }
                    };
                    if *resolution == [1, 1, 1] && points.is_empty() {
                        let pts: [Vec3; 8] = std::array::from_fn(|i| {
                            Vec3::new(corners[i][0], corners[i][1], corners[i][2])
                        });
                        let deformed = deform_lattice(&cur, &pts, op_id)?;
                        blend(&cur, deformed)
                    } else {
                        let (gu, gv, gw) = (
                            resolution[0] + 1,
                            resolution[1] + 1,
                            resolution[2] + 1,
                        );
                        let expect = gu * gv * gw;
                        if points.len() != expect {
                            return Err(format!(
                                "[CHECK] lattice modifier: resolution {resolution:?} requires {expect} control points, got {}",
                                points.len()
                            ));
                        }
                        if points
                            .iter()
                            .any(|p| !p[0].is_finite() || !p[1].is_finite() || !p[2].is_finite())
                        {
                            return Err(
                                "[CHECK] lattice modifier: control points must be finite".into(),
                            );
                        }
                        if corners
                            .iter()
                            .any(|c| !c[0].is_finite() || !c[1].is_finite() || !c[2].is_finite())
                        {
                            return Err("[CHECK] lattice modifier: corners must be finite".into());
                        }
                        let mut lo = Vec3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY);
                        let mut hi =
                            Vec3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
                        for c in corners.iter() {
                            lo.x = lo.x.min(c[0]);
                            lo.y = lo.y.min(c[1]);
                            lo.z = lo.z.min(c[2]);
                            hi.x = hi.x.max(c[0]);
                            hi.y = hi.y.max(c[1]);
                            hi.z = hi.z.max(c[2]);
                        }
                        let mut lattice = crate::core::lattice::LatticeObject::new(
                            "stack-lattice",
                            *resolution,
                            lo,
                            hi,
                        )?;
                        lattice.points =
                            points.iter().map(|p| Vec3::new(p[0], p[1], p[2])).collect();
                        lattice.interpolation = *interpolation;
                        let mut out = cur.clone();
                        out.vertex_normals.clear();
                        lattice.deform_mesh(&mut out);
                        blend(&cur, out)
                    }
                }
                ModifierKind::Curve {
                    path,
                    axis,
                    axis_negative,
                    radii,
                    tilts_deg,
                    stretch,
                } => {
                    let pts: Vec<Vec3> = path.iter().map(|p| Vec3::new(p[0], p[1], p[2])).collect();
                    deform_curve_ex(
                        &cur,
                        &pts,
                        *axis,
                        *axis_negative,
                        if radii.is_empty() { None } else { Some(radii.as_slice()) },
                        if tilts_deg.is_empty() {
                            None
                        } else {
                            Some(tilts_deg.as_slice())
                        },
                        *stretch,
                        op_id,
                    )?
                }
                ModifierKind::Symmetrize {
                    axis,
                    positive_to_negative,
                } => symmetrize_mesh(&cur, axis.as_char(), *positive_to_negative, op_id)?,
                ModifierKind::Screw {
                    axis,
                    angle_deg,
                    steps,
                    screw_offset,
                    merge_vertices,
                } => apply_screw(
                    &cur,
                    *axis,
                    *angle_deg,
                    *steps,
                    *screw_offset,
                    *merge_vertices,
                    op_id,
                )?,
                ModifierKind::Cast {
                    factor,
                    radius,
                    use_x,
                    use_y,
                    use_z,
                } => apply_cast(&cur, *factor, *radius, *use_x, *use_y, *use_z),
                ModifierKind::Smooth { factor, iterations } => {
                    apply_smooth(&cur, *factor, *iterations)
                }
                ModifierKind::SmoothBlender { factor, iterations } => {
                    apply_smooth(&cur, *factor * 0.5, *iterations)
                }
                ModifierKind::CorrectiveSmooth {
                    factor,
                    iterations,
                    scale,
                    length_weighted,
                    rest,
                } => {
                    let rest_verts: &[Vec3] = match rest {
                        Some(rest_mesh) => &rest_mesh.verts,
                        None => &stack_base_verts,
                    };
                    apply_corrective_smooth(
                        &cur,
                        rest_verts,
                        *factor,
                        *iterations,
                        *scale,
                        *length_weighted,
                    )?
                }
                ModifierKind::LaplacianDeform {
                    anchors,
                    rest,
                    iterations,
                } => {
                    let rest_verts: &[Vec3] = match rest {
                        Some(rest_mesh) => &rest_mesh.verts,
                        None => &stack_base_verts,
                    };
                    apply_laplacian_deform(&cur, rest_verts, anchors, *iterations)?
                }
                ModifierKind::Triangulate => apply_triangulate(&cur, op_id),
                ModifierKind::Wave {
                    height,
                    width,
                    speed,
                    time_offset,
                    center,
                } => apply_wave(&cur, *height, *width, *speed, *time_offset, *center)?,
                ModifierKind::Hook {
                    center,
                    falloff_radius,
                    translation,
                    falloff,
                    matrix,
                    vgroup,
                } => {
                    let vw = resolve_vertex_group_weights(&cur, &attributes, vgroup.as_deref());
                    apply_hook_ex(
                        &cur,
                        *center,
                        *falloff_radius,
                        *translation,
                        *falloff,
                        *matrix,
                        vw.as_deref(),
                    )?
                }
                ModifierKind::Displace {
                    strength,
                    mid_level,
                    direction,
                } => apply_displace(&cur, *strength, *mid_level, direction)?,
                ModifierKind::EdgeSplit { split_angle_deg } => {
                    apply_edge_split(&cur, *split_angle_deg, op_id)
                }
                ModifierKind::Boolean {
                    other,
                    op,
                    use_self,
                    solver,
                    collection,
                    material_mode,
                    hole_tolerant,
                    double_threshold,
                } => {
                    let solver_kind = match solver.trim().to_ascii_lowercase().as_str() {
                        "auto" => BoolSolver::Auto,
                        "exact" => BoolSolver::Exact,
                        "float" => BoolSolver::Float,
                        "manifold" => BoolSolver::Manifold,
                        other_solver => {
                            return Err(format!(
                                "[CHECK] boolean modifier: unknown solver '{other_solver}' (expected auto/exact/float/manifold)"
                            ))
                        }
                    };
                    let index_materials = match material_mode.trim().to_ascii_lowercase().as_str() {
                        "transfer" => false,
                        "index" => true,
                        other_mode => {
                            return Err(format!(
                                "[CHECK] boolean modifier: unknown material_mode '{other_mode}' (expected transfer/index)"
                            ))
                        }
                    };
                    if *use_self {
                        if !matches!(solver_kind, BoolSolver::Auto | BoolSolver::Exact) {
                            return Err(
                                "[CHECK] boolean modifier: self-union only supports auto or exact solver (kernel self-union is exact-only)"
                                    .into(),
                            );
                        }
                        // Re-audit residual of B9: the self branch must not
                        // silently ignore an unknown/non-union op string.
                        match op.trim().to_ascii_lowercase().as_str() {
                            "union" => crate::boolean::boolean_self_union(&cur, op_id)?,
                            "difference" | "diff" | "sub" | "intersect" => {
                                return Err(format!(
                                    "[CHECK] boolean modifier: self-boolean only supports union (got '{op}')"
                                ))
                            }
                            other_op => {
                                return Err(format!(
                                    "[CHECK] boolean modifier: unknown op '{other_op}' (expected difference/intersect/union)"
                                ))
                            }
                        }
                    } else {
                    let kind = match op.trim().to_ascii_lowercase().as_str() {
                        "difference" | "diff" | "sub" => BoolOp::Difference,
                        "intersect" => BoolOp::Intersect,
                        "union" => BoolOp::Union,
                        // Audit B9: unknown op strings must error instead of
                        // silently evaluating as Union.
                        other => {
                            return Err(format!(
                                "[CHECK] boolean modifier: unknown op '{other}' (expected difference/intersect/union)"
                            ))
                        }
                    };
                    // Collection operand (Blender operand_type=Collection):
                    // disjoint-union the collection meshes into one operand.
                    let operand: PolyMesh = if collection.is_empty() {
                        (**other).clone()
                    } else {
                        let mut merged = (*collection[0]).clone();
                        for extra in &collection[1..] {
                            merged.append_mesh(extra);
                        }
                        merged
                    };
                    boolean_op_opts(
                        &cur,
                        &operand,
                        kind,
                        Some("boolean"),
                        op_id,
                        BoolOptions {
                            solver: solver_kind,
                            index_materials,
                            hole_tolerant: *hole_tolerant,
                            double_threshold: *double_threshold,
                        },
                    )?
                    }
                }
                ModifierKind::Shrinkwrap {
                    target,
                    offset,
                    method,
                    snap_mode,
                    project_axis,
                    project_limit,
                    allow_positive_direction,
                    allow_negative_direction,
                    aux_target,
                    cull_face,
                    subsurf_levels,
                    vgroup,
                } => {
                    let vw = resolve_vertex_group_weights(&cur, &attributes, vgroup.as_deref());
                    apply_shrinkwrap_ex(
                        &cur,
                        target,
                        *offset,
                        ShrinkwrapOptions {
                            method: *method,
                            snap_mode: *snap_mode,
                            project_axis: project_axis
                                .as_ref()
                                .map(|a| Vec3::new(a[0], a[1], a[2])),
                            project_limit: *project_limit,
                            allow_positive: *allow_positive_direction,
                            allow_negative: *allow_negative_direction,
                            aux_target: aux_target.as_deref(),
                            cull_face: *cull_face,
                            subsurf_levels: *subsurf_levels,
                            vertex_weights: vw.as_deref(),
                        },
                    )?
                }
                ModifierKind::Wireframe { thickness, offset } => {
                    apply_wireframe(&cur, *thickness, *offset, op_id)?
                }
                ModifierKind::Decimate { ratio, mode } => match mode {
                    DecimateMode::Collapse => apply_decimate(&cur, *ratio, op_id)?,
                    DecimateMode::Dissolve => dissolve_limited(
                        &cur,
                        &EdgeSelector::All,
                        DissolveLimitedOptions::default(),
                        op_id,
                    )?,
                    DecimateMode::Unsubdivide => {
                        unsubdivide_faces(&cur, &FaceSelector::All, op_id)?
                    }
                },
                ModifierKind::Remesh {
                    voxel_size,
                    mode,
                    adaptivity,
                    smooth_iters,
                    octree_depth,
                } => crate::core::remesh::remesh_with_mode(
                    &cur,
                    &crate::core::remesh::VoxelRemeshOptions {
                        voxel_size: *voxel_size,
                        smooth_iters: *smooth_iters,
                        adaptivity: *adaptivity,
                        mode: *mode,
                        preserve_cavities: true,
                        calibrate_volume: true,
                        octree_depth: *octree_depth,
                    },
                    op_id,
                )?,
                ModifierKind::WeightedNormal {
                    weight,
                    mode,
                    thresh,
                    keep_sharp,
                    vgroup,
                    invert_vertex_group,
                } => {
                    // Audit E17: bake Blender-style weighted corner normals
                    // into the evaluated custom-normals channel AND face
                    // corner_normals so both `evaluate` and `evaluate_evaluated`
                    // preserve them identically.
                    let vertex_weights =
                        resolve_vertex_group_weights(&cur, &attributes, vgroup.as_deref());
                    let computed = cur.compute_weighted_corner_normals_ex(
                        *mode,
                        *weight,
                        *thresh,
                        *keep_sharp,
                        vertex_weights.as_deref(),
                        *invert_vertex_group,
                    );
                    let mut out = cur.clone();
                    let mut cursor = 0usize;
                    for f in &mut out.faces {
                        let n = f.verts.len();
                        if cursor + n <= computed.len() {
                            f.corner_normals = computed[cursor..cursor + n].to_vec();
                        }
                        cursor += n;
                    }
                    corner_custom_normals = Some(computed);
                    if *weight > 0.0 {
                        out.weighted_normals = true;
                    }
                    out
                }
                ModifierKind::Build { factor } => apply_build_reveal(&cur, *factor, op_id),
                ModifierKind::Explode { factor } => apply_explode(&cur, *factor),
                ModifierKind::Warp {
                    center,
                    axis,
                    angle_deg,
                    falloff_radius,
                } => apply_warp(&cur, *center, *axis, *angle_deg, *falloff_radius),
                ModifierKind::UVProject { scale, offset } => {
                    apply_uv_project(&cur, *scale, *offset)
                }
                ModifierKind::ShapeKey { target, factor } => {
                    apply_shape_key(&cur, target, *factor)?
                }
                ModifierKind::DataTransfer { source } => apply_data_transfer(&cur, source),
                ModifierKind::Skin { radius } => apply_skin(&cur, *radius, op_id)?,
                ModifierKind::MeshCache { path, frame } => apply_mesh_cache(&cur, path, *frame)?,
                ModifierKind::UVWarp { object } => apply_uv_warp(&cur, object),
                ModifierKind::WeightVGProximity {
                    center,
                    falloff_radius,
                } => apply_weight_proximity(&cur, *center, *falloff_radius),
                ModifierKind::Mask {
                    center,
                    falloff_radius,
                    invert,
                } => apply_mask(&cur, *center, *falloff_radius, *invert),
                ModifierKind::Multires {
                    levels,
                    strength,
                    apply_displacements,
                } => apply_multires(
                    &cur,
                    &multires_layers,
                    *levels,
                    *strength,
                    *apply_displacements,
                    op_id,
                )?,
                ModifierKind::Surface {
                    target,
                    offset,
                    factor,
                } => apply_surface(&cur, target, *offset, *factor),
                ModifierKind::NormalEdit { mode, center, axis } => {
                    let computed = normal_edit_corner_normals(&cur, mode, *center, *axis)?;
                    let mut out = cur.clone();
                    let mut cursor = 0usize;
                    for f in &mut out.faces {
                        let n = f.verts.len();
                        if cursor + n <= computed.len() {
                            f.corner_normals = computed[cursor..cursor + n].to_vec();
                        }
                        cursor += n;
                    }
                    corner_custom_normals = Some(computed);
                    out
                }
            };
            if let Some(normals) = &corner_custom_normals {
                let corners_now: usize = cur.faces.iter().map(|f| f.verts.len()).sum();
                if normals.len() != corners_now {
                    corner_custom_normals = None;
                }
            }
            let preserves_layers = matches!(
                entry.kind,
                ModifierKind::Multires { .. }
                    | ModifierKind::Subsurf { .. }
                    | ModifierKind::SubsurfLimit { .. }
            );
            if !preserves_layers && cur.verts.len() != verts_before {
                multires_layers.clear();
            }
        }
        Ok(EvaluatedMesh {
            mesh: cur,
            attributes,
            corner_custom_normals,
            multires_layers,
        })
    }
}
