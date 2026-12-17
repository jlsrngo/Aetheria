//! Public boolean entry points, normalization, and perturbation retries.
use super::prelude::*;
use super::*;

/// Execute a scale-invariant, tolerance-guided BVH-localized CSG boolean operation
/// between two closed solids, with post-assembly manifold repair and perturbation retries.
/// Largest combined-extent / thinnest-operand-dimension ratio handled by normalizing to the
/// combined extent. Past it the operands are normalized to the thin feature instead.
pub(crate) const BOOL_FEATURE_RATIO: f64 = 32.0;
/// Upper bound on normalized coordinates (keeps absolute tolerances far above f64 round-off).
pub(crate) const BOOL_MAX_NORM_EXTENT: f64 = 1.0e6;

pub(crate) fn is_clean_solid(m: &PolyMesh) -> bool {
    if m.faces.is_empty() {
        return true;
    }
    let inv = crate::invariants::MeshInvariants::compute(m);
    inv.watertight
        && inv.consistent_winding
        && inv.non_manifold_edges == 0
        && inv.boundary_edges == 0
        && inv.nan_verts == 0
}

/// Clean-solid acceptance including a budget-bounded self-intersection
/// probe (audit B2: `is_clean_solid` alone misses self-intersecting
/// results). Only a confirmed overlap rejects; an exhausted budget
/// (`Unverified`) accepts to avoid spurious failures on huge meshes.
fn clean_and_sound(m: &PolyMesh) -> bool {
    is_clean_solid(m)
        && check_self_intersections(m, SELF_INTERSECTION_BUDGET) != OverlapCheck::Overlap
}

/// Loose operand-volume bounds for a boolean result (audit B3 volume
/// verification): Union in [max, sum], Difference in [0, |A|],
/// Intersect in [0, min]. Skipped (accepts) unless both operands are
/// clean solids with trustworthy volumes; slack absorbs the micro-
/// perturbation drift (~1e-4 relative) this guards against accepting.
/// True winding solid volume of a possibly multi-shell mesh
/// (audit B12): algebraic signed volume double-counts same-winding
/// nested shells (outer 64 + inner 8 = 72 for a solid of 64).
/// Per shell: signed_vol * ([wn behind face != 0] - [wn ahead != 0]),
/// sampled by winding number either side of a face.
fn winding_solid_volume(mesh: &PolyMesh) -> f64 {
    let groups = connected_face_groups(mesh);
    if groups.len() <= 1 {
        return mesh.signed_volume().abs();
    }
    let mut tag_table = Vec::new();
    let tris = super::classify::extract_tris(mesh, None, &[], 0, &mut tag_table);
    let diag = mesh.aabb().size().len().max(1e-12);
    let eps = diag * 1e-5;
    let mut total = 0.0f64;
    for g in &groups {
        if g.is_empty() {
            continue;
        }
        let sub = submesh_faces(mesh, g);
        let sv = sub.signed_volume();
        if sv.abs() < 1e-18 {
            continue;
        }
        let fi = g[0];
        let f = &mesh.faces[fi];
        if f.verts.len() < 3 {
            continue;
        }
        let n = mesh.face_normal(fi);
        if n.len_sq() < 1e-18 {
            continue;
        }
        let nu = n.normalized();
        let mut cen = Vec3::ZERO;
        for &vi in &f.verts {
            cen += mesh.verts[vi];
        }
        cen = cen / f.verts.len() as f64;
        let wn_behind = super::bvh::winding_number(&tris, cen - nu * eps).round();
        let wn_ahead = super::bvh::winding_number(&tris, cen + nu * eps).round();
        let term = (wn_behind != 0.0) as i32 - (wn_ahead != 0.0) as i32;
        total += sv * term as f64;
    }
    total.abs()
}

fn result_volume_sane(op: BoolOp, a: &PolyMesh, b: &PolyMesh, cand: &PolyMesh) -> bool {
    if !is_clean_solid(a) || !is_clean_solid(b) {
        return true;
    }
    let (va, vb) = (winding_solid_volume(a), winding_solid_volume(b));
    let vc = winding_solid_volume(cand);
    if !va.is_finite() || !vb.is_finite() || !vc.is_finite() {
        return false;
    }
    let slack = 2e-3 * (va + vb) + 1e-12;
    match op {
        BoolOp::Union => vc >= va.max(vb) - slack && vc <= va + vb + slack,
        BoolOp::Difference => vc <= va + slack,
        BoolOp::Intersect => vc <= va.min(vb) + slack,
    }
}

/// Volume-drift gate for perturbed candidates when operand volumes are
/// not trustworthy (non-clean operands): algebraic volume must not move
/// materially vs the unperturbed float base result. Slack mirrors
/// `result_volume_sane` (micro-perturbation drift is ~1e-4 relative;
/// 2e-3 of operand volume scale gives an order of magnitude headroom).
fn perturbation_drift_sane(a: &PolyMesh, b: &PolyMesh, base: &PolyMesh, cand: &PolyMesh) -> bool {
    let vb = base.signed_volume().abs();
    let vc = cand.signed_volume().abs();
    if !vb.is_finite() || !vc.is_finite() {
        return false;
    }
    let slack = 2e-3 * (a.signed_volume().abs() + b.signed_volume().abs()) + 1e-12;
    (vc - vb).abs() <= slack
}

/// Dissolve one vertex of each zero-area sliver face (near-coincident
/// or collinear assembly-intersection vertices) using the kernel
/// dissolve (Blender dissolve_verts join semantics), keeping the
/// mesh watertight. Accepted only when the final mesh is strictly
/// valid, clean-sounding, and volume-sane.
/// Absorb a collinear degenerate triangle `fi` (`a -> mid -> c -> a` with
/// longest edge `c -> a`) into the adjacent face `fj` sharing `a -> c` by
/// inserting `mid` into `fj`'s loop (`a -> c` becomes `a -> mid -> c`) and
/// deleting `fi`. Preserves manifold topology and exact geometry.
fn absorb_collinear_sliver(cand: &mut PolyMesh, fi: usize) -> bool {
    if fi >= cand.faces.len() || cand.faces[fi].verts.len() != 3 {
        return false;
    }
    let fv = [
        cand.faces[fi].verts[0],
        cand.faces[fi].verts[1],
        cand.faces[fi].verts[2],
    ];
    let mut best_k = 0usize;
    let mut best_len_sq = -1.0f64;
    for k in 0..3 {
        let a = fv[k];
        let c = fv[(k + 2) % 3];
        let l2 = (cand.verts[c] - cand.verts[a]).len_sq();
        if l2 > best_len_sq {
            best_len_sq = l2;
            best_k = k;
        }
    }
    if best_len_sq <= 1e-30 {
        return false;
    }
    let a = fv[best_k];
    let mid = fv[(best_k + 1) % 3];
    let c = fv[(best_k + 2) % 3];
    if a == mid || mid == c || a == c {
        return false;
    }

    let mut target: Option<(usize, usize)> = None;
    for (fj, f) in cand.faces.iter().enumerate() {
        if fj == fi {
            continue;
        }
        let n = f.verts.len();
        if n < 3 {
            continue;
        }
        for j in 0..n {
            if f.verts[j] == a && f.verts[(j + 1) % n] == c {
                if target.is_some() {
                    return false;
                }
                target = Some((fj, j));
            }
        }
    }
    let Some((fj, j)) = target else {
        return false;
    };
    if cand.faces[fj].verts.contains(&mid) {
        return false;
    }

    let ac = cand.verts[c] - cand.verts[a];
    let t = ((cand.verts[mid] - cand.verts[a]).dot(ac) / best_len_sq).clamp(0.0, 1.0) as f32;
    let n = cand.faces[fj].verts.len();
    let j_next = (j + 1) % n;
    cand.faces[fj].verts.insert(j + 1, mid);
    if cand.faces[fj].uvs.len() == n {
        let u0 = cand.faces[fj].uvs[j];
        let u1 = cand.faces[fj].uvs[j_next];
        let uv = [u0[0] + (u1[0] - u0[0]) * t, u0[1] + (u1[1] - u0[1]) * t];
        cand.faces[fj].uvs.insert(j + 1, uv);
    }
    if cand.faces[fj].colors.len() == n {
        let c0 = cand.faces[fj].colors[j];
        let c1 = cand.faces[fj].colors[j_next];
        let col = [
            c0[0] + (c1[0] - c0[0]) * t,
            c0[1] + (c1[1] - c0[1]) * t,
            c0[2] + (c1[2] - c0[2]) * t,
            c0[3] + (c1[3] - c0[3]) * t,
        ];
        cand.faces[fj].colors.insert(j + 1, col);
    }
    if cand.faces[fj].corner_normals.len() == n {
        let n0 = cand.faces[fj].corner_normals[j];
        let n1 = cand.faces[fj].corner_normals[j_next];
        let nm = n0.lerp(n1, t as f64);
        let nm = if nm.len_sq() > 1e-24 { nm.normalized() } else { n0 };
        cand.faces[fj].corner_normals.insert(j + 1, nm);
    }
    for layer in cand.uv_layers.values_mut() {
        if let Some(fuvs) = layer.get_mut(fj) {
            if fuvs.len() == n {
                let u0 = fuvs[j];
                let u1 = fuvs[j_next];
                let uv = [u0[0] + (u1[0] - u0[0]) * t, u0[1] + (u1[1] - u0[1]) * t];
                fuvs.insert(j + 1, uv);
            }
        }
        if fi < layer.len() {
            layer.remove(fi);
        }
    }
    for layer in cand.color_layers.values_mut() {
        if let Some(fcols) = layer.get_mut(fj) {
            if fcols.len() == n {
                let c0 = fcols[j];
                let c1 = fcols[j_next];
                let col = [
                    c0[0] + (c1[0] - c0[0]) * t,
                    c0[1] + (c1[1] - c0[1]) * t,
                    c0[2] + (c1[2] - c0[2]) * t,
                    c0[3] + (c1[3] - c0[3]) * t,
                ];
                fcols.insert(j + 1, col);
            }
        }
        if fi < layer.len() {
            layer.remove(fi);
        }
    }
    if !cand.sharp_faces.is_empty() {
        let updated: std::collections::BTreeSet<usize> = cand
            .sharp_faces
            .iter()
            .filter_map(|&idx| {
                if idx == fi {
                    None
                } else if idx > fi {
                    Some(idx - 1)
                } else {
                    Some(idx)
                }
            })
            .collect();
        cand.sharp_faces = updated;
    }
    cand.faces.remove(fi);
    true
}

fn try_dissolve_slivers(m: &PolyMesh, op: BoolOp, a: &PolyMesh, b: &PolyMesh) -> Option<PolyMesh> {
    let mut cand = m.clone();
    for _ in 0..32 {
        let inv = crate::invariants::MeshInvariants::compute(&cand);
        if inv.degenerate_faces == 0 {
            break;
        }
        let fi = (0..cand.faces.len()).find(|&fi| cand.face_area(fi) < 1e-12)?;
        if absorb_collinear_sliver(&mut cand, fi) {
            let ninv = crate::invariants::MeshInvariants::compute(&cand);
            if ninv.degenerate_faces < inv.degenerate_faces
                && ninv.boundary_edges == inv.boundary_edges
                && ninv.non_manifold_edges == 0
            {
                continue;
            }
        }
        let verts: Vec<usize> = cand.faces[fi].verts.iter().copied().collect();
        let mut progressed = false;
        for &vi in &verts {
            if let Ok(next) = crate::ops::dissolve_verts(&cand, &[vi], 0) {
                let ninv = crate::invariants::MeshInvariants::compute(&next);
                if ninv.degenerate_faces < inv.degenerate_faces
                    && ninv.boundary_edges == inv.boundary_edges
                    && ninv.non_manifold_edges == 0
                {
                    cand = next;
                    progressed = true;
                    break;
                }
            }
        }
        if !progressed {
            return None;
        }
    }
    let inv = crate::invariants::MeshInvariants::compute(&cand);
    if inv.degenerate_faces == 0 && inv.is_valid_solid() && clean_and_sound(&cand) && result_volume_sane(op, a, b, &cand) {
        Some(cand)
    } else {
        None
    }
}

/// Try to remove zero-area sliver faces left by assembly welding
/// tolerance (near-coincident intersection vertices): targeted
/// vertex dissolve first, then escalating weld-and-clean as fallback,
/// accepting only degenerate-free, clean, volume-sane results.
fn try_weld_degenerate(m: &PolyMesh, op: BoolOp, a: &PolyMesh, b: &PolyMesh, scale: f64) -> Option<PolyMesh> {
    // Targeted dissolve first: global weld at these tolerances is too
    // destructive on legitimately quantized meshes (grid spacing
    // ~1e-5), collapsing hundreds of valid faces.
    if let Some(cand) = try_dissolve_slivers(m, op, a, b) {
        return Some(cand);
    }
    let mut min_feat = scale;
    for bb in [a.aabb(), b.aabb()] {
        if bb.is_valid() {
            let s = bb.size();
            for d in [s.x, s.y, s.z] {
                if d > 0.0 && d < min_feat {
                    min_feat = d;
                }
            }
        }
    }
    for mult in [1e-8, 1e-6, 1e-5, 3e-5, 1e-4, 3e-4] {
        let tol = (mult * scale).max(1e-9);
        // Never weld with a tolerance comparable to an operand's smallest
        // dimension, which would collapse an entire small cutter/feature.
        if tol >= 0.1 * min_feat {
            continue;
        }
        let mut cand = m.clone();
        cand.weld_and_clean(tol);
        if crate::invariants::MeshInvariants::compute(&cand).degenerate_faces == 0
            && clean_and_sound(&cand)
            && result_volume_sane(op, a, b, &cand)
        {
            return Some(cand);
        }
    }
    None
}

/// Run the exact arrangement and return its result only when it is a
/// clean, non-self-intersecting solid (audit B3 preferred reference).
fn validated_exact(
    a: &PolyMesh,
    b: &PolyMesh,
    op: BoolOp,
    op_id: u32,
    index_materials: bool,
    hole_tolerant: bool,
) -> Option<PolyMesh> {
    let exact =
        super::imesh::imesh_boolean_op(a, b, op, op_id, index_materials, hole_tolerant).ok()?;
    let exact = if crate::invariants::MeshInvariants::compute(&exact).degenerate_faces > 0 {
        let (ba, bb) = (a.aabb(), b.aabb());
        let scale = if ba.is_valid() && bb.is_valid() {
            (ba.max.max(bb.max) - ba.min.min(bb.min)).len().max(1e-6)
        } else {
            1.0
        };
        try_weld_degenerate(&exact, op, a, b, scale)?
    } else {
        exact
    };
    (clean_and_sound(&exact) && result_volume_sane(op, a, b, &exact)).then_some(exact)
}

fn finalize_boolean_attrs(
    a: &PolyMesh,
    b: &PolyMesh,
    mut out: PolyMesh,
    transfer_face_corner: bool,
) -> PolyMesh {
    if out.faces.is_empty() {
        return out;
    }
    if crate::core::model::attribute_transfer::mesh_has_transferable_attrs(a, transfer_face_corner)
        || crate::core::model::attribute_transfer::mesh_has_transferable_attrs(
            b,
            transfer_face_corner,
        )
    {
        let src = crate::core::model::attribute_transfer::combine_attribute_sources(&[a, b]);
        out.transfer_attributes_with_policy(&src, false, transfer_face_corner);
    }
    out
}

pub(crate) fn boolean_op_base_with_tol(
    a: &PolyMesh,
    b: &PolyMesh,
    op: BoolOp,
    b_name: Option<&str>,
    op_id: u32,
    index_materials: bool,
    double_threshold: f64,
) -> Result<PolyMesh, String> {
    let (res, _) = boolean_op_base_tracked(
        a,
        b,
        op,
        b_name,
        op_id,
        index_materials,
        false,
        double_threshold,
    )?;
    Ok(res)
}

/// Float boolean pass with configurable inner perturbation and threshold tracking
/// (`allow_inner_perturb = false` runs unperturbed float only, audit B3).
#[expect(
    clippy::too_many_arguments,
    reason = "internal float boolean helper threading perturbation and threshold flags"
)]
pub(crate) fn boolean_op_base_tracked(
    a: &PolyMesh,
    b: &PolyMesh,
    op: BoolOp,
    b_name: Option<&str>,
    op_id: u32,
    index_materials: bool,
    allow_inner_perturb: bool,
    double_threshold: f64,
) -> Result<(PolyMesh, bool), String> {
    let (res, perturbed) = boolean_op_unchecked_ex(
        a,
        b,
        op,
        b_name,
        op_id,
        index_materials,
        allow_inner_perturb,
        double_threshold,
    )?;
    if let Some(msg) = silent_noop_reason(a, b, op, &res) {
        return Err(msg);
    }
    Ok((res, perturbed))
}

fn submesh_faces(mesh: &PolyMesh, face_ids: &[usize]) -> PolyMesh {
    let mut used: Vec<usize> = Vec::new();
    for &fi in face_ids {
        for &vi in &mesh.faces[fi].verts {
            if !used.contains(&vi) {
                used.push(vi);
            }
        }
    }
    used.sort_unstable();
    let remap: std::collections::BTreeMap<usize, usize> =
        used.iter().enumerate().map(|(i, &v)| (v, i)).collect();
    let mut sub = PolyMesh::new();
    sub.materials = mesh.materials.clone();
    sub.surfaces = mesh.surfaces.clone();
    sub.smooth_angle_deg = mesh.smooth_angle_deg;
    sub.weighted_normals = mesh.weighted_normals;
    for &vi in &used {
        sub.add_vert(mesh.verts[vi]);
    }
    for &fi in face_ids {
        let mut f = mesh.faces[fi].clone();
        f.verts = f.verts.iter().map(|&vi| remap[&vi]).collect();
        sub.faces.push(f);
    }
    sub
}

/// Self-union of a multi-shell mesh (Blender Boolean `use_self`, scoped):
/// split the mesh into connected shells and union them pairwise with
/// [`boolean_op`]. A single connected self-intersecting shell is first
/// attempted through the two-operand pipeline against itself, then
/// through the arrangement-lite splitter (`arrange::arrange_self_union`);
/// results are accepted only when verified clean solids without
/// self-intersections, otherwise an explicit error is returned (exact
/// IMesh arrangement remains future work). Isolated vertices are dropped.
pub fn boolean_self_union(mesh: &PolyMesh, op_id: u32) -> Result<PolyMesh, String> {
    if mesh.faces.is_empty() {
        return Err("[CHECK] boolean self-union: empty mesh".into());
    }
    let groups = connected_face_groups(mesh);
    if groups.len() <= 1 {
        if has_self_intersections(mesh) {
            // Attempt the full two-operand pipeline against itself and
            // accept only a verified-clean result (mild crossings often
            // resolve through subdivision + perturbation retries);
            // otherwise reject explicitly instead of returning garbage.
            if let Ok(res) = boolean_op(mesh, mesh, BoolOp::Union, None, op_id) {
                if is_clean_solid(&res) && !has_self_intersections(&res) {
                    return Ok(res);
                }
            }
            // Audit BD-N5: the exact self-union fallback obeys the same
            // face cap as Auto's exact attempts (explicit Exact opt-in
            // via boolean_op_with_solver remains uncapped by design).
            if mesh.faces.len() <= EARLY_EXACT_MAX_FACES {
                if let Ok(res) = super::imesh::imesh_self_union(mesh, op_id) {
                    return Ok(res);
                }
            }
            if let Ok(res) = super::arrange::arrange_self_union(mesh, op_id) {
                if super::arrange::arrangement_acceptable(&res) {
                    return Ok(res);
                }
            }
            return Err(
                "[CHECK] boolean self-union: single-component mesh self-intersects and \
                 failed exact IMesh / arrangement-lite validation"
                    .into(),
            );
        }
        return Ok(mesh.clone());
    }
    let mut acc: Option<PolyMesh> = None;
    for group in &groups {
        let sub = submesh_faces(mesh, group);
        acc = Some(match acc {
            None => sub,
            Some(a) => boolean_op(&a, &sub, BoolOp::Union, None, op_id)?,
        });
    }
    Ok(acc.unwrap_or_else(|| mesh.clone()))
}

/// Solver selection for [`boolean_op_with_solver`] / [`boolean_op_opts`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BoolSolver {
    /// Float kernel first; exact arrangement before micro-perturbations for
    /// coplanar contacts; perturbation/repair fallbacks after.
    #[default]
    Auto,
    /// Exact rational arrangement only (Blender "Exact" analogue): preserves
    /// input geometry by construction; errors instead of falling back when
    /// the arrangement fails validation.
    Exact,
    /// Float kernel with perturbation/repair fallbacks, never exact.
    Float,
    /// Closed oriented 2-manifold solver (Blender 4.5+/5.x "Manifold" analogue):
    /// requires PWN closed manifold inputs, uses exact manifold topology without
    /// perturbation fallbacks, and errors deterministically on invalid operands.
    Manifold,
}

/// Full option bundle for [`boolean_op_opts`] (Blender Boolean modifier parity:
/// solver, material_mode, hole_tolerant, double_threshold).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BoolOptions {
    pub solver: BoolSolver,
    pub index_materials: bool,
    pub hole_tolerant: bool,
    pub double_threshold: f64,
}

impl Default for BoolOptions {
    fn default() -> Self {
        Self {
            solver: BoolSolver::Auto,
            index_materials: false,
            hole_tolerant: false,
            double_threshold: 1e-6,
        }
    }
}

/// Face-count cap for exact attempts in [`boolean_op`] (early coplanar and
/// late fallback). The exact rational arrangement is orders of magnitude
/// slower than the float kernel on generic coordinates, so Auto bounds
/// both attempts to operand pairs whose arrangement cost stays small.
pub(crate) const EARLY_EXACT_MAX_FACES: usize = 4000;

fn face_plane(m: &PolyMesh, verts: &[usize]) -> Option<(Vec3, f64, Vec3, f64)> {
    if verts.len() < 3 {
        return None;
    }
    let p = |i: usize| m.verts[verts[i]];
    let mut normal = Vec3::ZERO;
    for i in 1..verts.len() - 1 {
        let n = (p(i) - p(0)).cross(p(i + 1) - p(0));
        if n.len() > 0.0 {
            normal = n;
            break;
        }
    }
    if normal.len() == 0.0 {
        return None;
    }
    let n = normal.normalized();
    let centroid = verts
        .iter()
        .map(|&i| m.verts[i])
        .fold(Vec3::ZERO, |acc, v| acc + v)
        * (1.0 / verts.len() as f64);
    let radius = verts
        .iter()
        .map(|&i| (m.verts[i] - centroid).len())
        .fold(0.0f64, f64::max);
    Some((n, n.dot(centroid), centroid, radius))
}

/// True when some face pair of the operands is coplanar with overlapping
/// support — the configuration where micro-perturbing operand B shifts the
/// result volume and the exact arrangement preserves the input geometry.
fn has_coplanar_contact(a: &PolyMesh, b: &PolyMesh, scale: f64) -> bool {
    coplanar_overlap_pair_count(a, b, scale) > 0
}

/// Number of operand face pairs that are coplanar with overlapping
/// support. Extensive coincident overlap (e.g. coincident rotated
/// cylinders) makes the exact arrangement explode combinatorially
/// (measured 28 s for one 36-face union vs 13 ms float), so the Auto
/// chain only prefers exact for perturbed results when this count is
/// small (audit B3 follow-up: exact-first-everywhere hung
/// `test_strict_patterns_zero_vol_and_scale_invariant_csg`).
fn coplanar_overlap_pair_count(a: &PolyMesh, b: &PolyMesh, scale: f64) -> usize {
    let tol = 1e-7 * scale.max(1.0);
    let planes_b: Vec<(Vec3, f64, Vec3, f64)> =
        b.faces.iter().filter_map(|f| face_plane(b, &f.verts)).collect();
    let mut count = 0usize;
    for fa in &a.faces {
        let Some((na, da, ca, ra)) = face_plane(a, &fa.verts) else {
            continue;
        };
        for (nb, _db, cb, rb) in &planes_b {
            if na.dot(*nb).abs() < 1.0 - 1e-9 {
                continue;
            }
            if (na.dot(*cb) - da).abs() > tol {
                continue;
            }
            if (ca - *cb).len() > ra + rb {
                continue;
            }
            count += 1;
        }
    }
    count
}

/// Runs the float boolean with verified fallbacks (audit B2/B3):
/// a pure (unperturbed) clean float result is accepted directly; a
/// dirty coplanar base tries the exact arrangement before the outer
/// perturbation fallbacks (GEO-01 culprit class); a perturbed-clean
/// result is volume-verified and defers to exact only for sparse
/// coplanar overlap (extensive coincidence makes exact explode —
/// measured 28 s vs 13 ms float on coincident rotated cylinders);
/// acceptance requires a clean solid without confirmed
/// self-intersections (B2); when every path fails validation the
/// operation errors explicitly instead of returning a dirty mesh as
/// `Ok` (B2, matching Blender's manifold error).
/// Split any pinched (non-manifold) vertices into one vertex per edge-connected
/// triangle fan so manifold topology is restored without altering geometry.
fn split_non_manifold_verts(m: &mut PolyMesh) {
    let nv = m.verts.len();
    if nv == 0 || m.faces.is_empty() {
        return;
    }
    let mut vert_corners: Vec<Vec<(usize, usize, usize)>> = vec![Vec::new(); nv];
    for (fi, f) in m.faces.iter().enumerate() {
        let k = f.verts.len();
        if k < 3 {
            continue;
        }
        for i in 0..k {
            let v = f.verts[i];
            if v < nv {
                let prev = f.verts[(i + k - 1) % k];
                let next = f.verts[(i + 1) % k];
                vert_corners[v].push((fi, prev, next));
            }
        }
    }
    for v in 0..nv {
        let corners = &vert_corners[v];
        let deg = corners.len();
        if deg <= 1 {
            continue;
        }
        let mut parent: Vec<usize> = (0..deg).collect();
        let find = |p: &mut Vec<usize>, mut x: usize| -> usize {
            while p[x] != x {
                p[x] = p[p[x]];
                x = p[x];
            }
            x
        };
        let mut nbr_map: std::collections::HashMap<usize, usize> =
            std::collections::HashMap::with_capacity(deg * 2);
        for (ci, &(_, prev, next)) in corners.iter().enumerate() {
            for nbr in [prev, next] {
                if let Some(&other) = nbr_map.get(&nbr) {
                    let ra = find(&mut parent, other);
                    let rb = find(&mut parent, ci);
                    if ra != rb {
                        parent[rb] = ra;
                    }
                } else {
                    nbr_map.insert(nbr, ci);
                }
            }
        }
        let roots: Vec<usize> = (0..deg).map(|ci| find(&mut parent, ci)).collect();
        let r0 = roots[0];
        if roots.iter().all(|&r| r == r0) {
            continue;
        }
        let mut fan_acc: std::collections::HashMap<usize, Vec3> =
            std::collections::HashMap::new();
        for (ci, &(_, prev, next)) in corners.iter().enumerate() {
            let acc = fan_acc.entry(roots[ci]).or_insert(Vec3::ZERO);
            *acc += (m.verts[prev] - m.verts[v]) + (m.verts[next] - m.verts[v]);
        }
        let d0 = fan_acc.get(&r0).copied().unwrap_or(Vec3::ZERO);
        let d0 = if d0.len_sq() > 1e-24 { d0.normalized() } else { Vec3::ZERO };
        let diag = m.aabb().size().len().max(1e-6);
        let nudge = (diag * 1e-5).max(1e-8);
        let v_pos = m.verts[v];
        let mut new_verts_by_root: std::collections::HashMap<usize, usize> =
            std::collections::HashMap::new();
        for (ci, &(fi, _, _)) in corners.iter().enumerate() {
            let r = roots[ci];
            if r == r0 {
                continue;
            }
            let new_v = *new_verts_by_root.entry(r).or_insert_with(|| {
                let dr_raw = fan_acc.get(&r).copied().unwrap_or(Vec3::ZERO);
                let dr = if dr_raw.len_sq() > 1e-24 { dr_raw.normalized() } else { Vec3::ZERO };
                let sep = dr - d0;
                let dir = if sep.len_sq() > 1e-12 { sep.normalized() } else { dr };
                m.add_vert(v_pos + dir * nudge)
            });
            for vi in &mut m.faces[fi].verts {
                if *vi == v {
                    *vi = new_v;
                }
            }
        }
    }
}

fn accept_clean_candidate(
    mut cand: PolyMesh,
    op: BoolOp,
    a: &PolyMesh,
    b: &PolyMesh,
    scale: f64,
) -> Option<PolyMesh> {
    let inv0 = crate::invariants::MeshInvariants::compute(&cand);
    let was_split = inv0.boundary_edges == 0 && inv0.non_manifold_edges == 0 && inv0.non_manifold_verts > 0;
    if was_split {
        split_non_manifold_verts(&mut cand);
    }
    let cs = clean_and_sound(&cand);
    let vs = result_volume_sane(op, a, b, &cand);
    if !cs || !vs {
        if was_split {
            let (si, w) = check_self_intersections_with_witness(&cand, SELF_INTERSECTION_BUDGET);
            eprintln!("after split: cs={cs} vs={vs} si={si:?} witness={w:?}");
        }
        return None;
    }
    let out = if crate::invariants::MeshInvariants::compute(&cand).degenerate_faces > 0 {
        try_weld_degenerate(&cand, op, a, b, scale).unwrap_or(cand)
    } else {
        cand
    };
    Some(finalize_boolean_attrs(a, b, out, true))
}

#[expect(
    clippy::too_many_arguments,
    reason = "boolean execution kernel orchestrates solver fallback chain and tolerance config"
)]
fn boolean_op_impl(
    a: &PolyMesh,
    b: &PolyMesh,
    op: BoolOp,
    b_name: Option<&str>,
    op_id: u32,
    allow_exact: bool,
    index_materials: bool,
    hole_tolerant: bool,
    double_threshold: f64,
) -> Result<PolyMesh, String> {
    if !double_threshold.is_finite() || double_threshold < 0.0 {
        return Err(format!(
            "[CHECK] boolean: double_threshold must be finite and >= 0 (got {double_threshold})"
        ));
    }
    // Audit B2: non-finite operand geometry can only produce garbage
    // (often a plausible-looking empty result); fail explicitly.
    if a.verts.iter().chain(b.verts.iter()).any(|v| !v.is_finite()) {
        return Err("[CHECK] boolean failed validation: operand contains non-finite vertices".into());
    }
    let (ba, bb) = (a.aabb(), b.aabb());
    let aabbs_valid = ba.is_valid() && bb.is_valid();
    let scale = if aabbs_valid {
        (ba.max.max(bb.max) - ba.min.min(bb.min)).len().max(1e-6)
    } else {
        1.0
    };
    let within_cap = a.faces.len() + b.faces.len() <= EARLY_EXACT_MAX_FACES;
    let mut exact_tried = false;

    // Step 1 (B3): Pure unperturbed Float first (no inner perturbations yet).
    let base = boolean_op_base_tracked(
        a,
        b,
        op,
        b_name,
        op_id,
        index_materials,
        false,
        double_threshold,
    )
    .map(|(m, _)| m);
    if let Ok(m) = &base {
        if let Some(accepted) = accept_clean_candidate(m.clone(), op, a, b, scale) {
            return Ok(accepted);
        }
    }

    // Step 2 (B3): Coplanar contact tries Exact BEFORE any inner or outer perturbation!
    if allow_exact && aabbs_valid && within_cap && has_coplanar_contact(a, b, scale) {
        let coplanar_pairs = coplanar_overlap_pair_count(a, b, scale);
        if coplanar_pairs <= 16 {
            exact_tried = true;
            if let Some(exact) = validated_exact(a, b, op, op_id, index_materials, hole_tolerant) {
                return Ok(exact);
            }
        }
    }

    if !aabbs_valid {
        return match base {
            Ok(m) if clean_and_sound(&m) => Ok(finalize_boolean_attrs(a, b, m, true)),
            Ok(_) => Err(format!(
                "[CHECK] boolean {op:?} failed validation: operands have invalid bounds and the float result is not a clean solid"
            )),
            Err(e) => Err(e),
        };
    }

    let operands_clean = is_clean_solid(a) && is_clean_solid(b);

    // Step 3: Inner perturbations on unperturbed failure / grazing curves (only after exact had its turn).
    if let Ok((inner_cand, true)) = boolean_op_base_tracked(
        a,
        b,
        op,
        b_name,
        op_id,
        index_materials,
        true,
        double_threshold,
    ) {
        let drift_ok = operands_clean
            || match &base {
                Ok(base_mesh) => perturbation_drift_sane(a, b, base_mesh, &inner_cand),
                Err(_) => true,
            };
        if drift_ok {
            if let Some(accepted) = accept_clean_candidate(inner_cand, op, a, b, scale) {
                return Ok(accepted);
            }
        }
    }

    // Step 4: Deterministic outer micro-perturbations (~2e-6 .. 2e-4 of scene scale).
    const PERTURBS: [([f64; 3], f64); 5] = [
        ([1.7320508e-6, -2.2360679e-6, 1.4142135e-6], 1.0 + 1.1e-6),
        ([-2.6457513e-6, 1.7320508e-6, -1.9129311e-6], 1.0 - 1.3e-6),
        ([3.1622776e-6, 2.4494897e-6, -2.8284271e-6], 1.0 + 2.3e-6),
        ([-5.1961524e-6, -3.7416573e-6, 4.1231056e-6], 1.0 + 3.7e-6),
        ([1.4142135e-4, -1.7320508e-4, 1.1547005e-4], 1.0 + 1.3e-4),
    ];

    let center_b = b.aabb().center();
    for &(shift, s_fac) in &PERTURBS {
        let mut b_nudged = b.clone();
        let d = Vec3::new(shift[0] * scale, shift[1] * scale, shift[2] * scale);
        b_nudged.translate(Vec3::new(-center_b.x, -center_b.y, -center_b.z));
        b_nudged.scale(Vec3::new(s_fac, s_fac, s_fac));
        b_nudged.translate(center_b + d);
        if let Ok(cand) = boolean_op_base_with_tol(
            a,
            &b_nudged,
            op,
            b_name,
            op_id,
            index_materials,
            double_threshold,
        ) {
            let drift_ok = operands_clean
                || match &base {
                    Ok(base_mesh) => perturbation_drift_sane(a, b, base_mesh, &cand),
                    Err(_) => true,
                };
            if drift_ok {
                if let Some(accepted) = accept_clean_candidate(cand, op, a, b, scale) {
                    return Ok(accepted);
                }
            }
        }
    }

    if let Ok(ref m) = base {
        let inv = crate::invariants::MeshInvariants::compute(m);
        if inv.boundary_edges > 0 && inv.boundary_edges <= 32 && inv.non_manifold_edges == 0 {
            let (repaired, _) = crate::repair::repair_topology(m, 1e-6, 0.0, true, op_id);
            if let Some(accepted) = accept_clean_candidate(repaired, op, a, b, scale) {
                return Ok(accepted);
            }
        }
    }

    // Audit B11: late exact attempt bounded by EARLY_EXACT_MAX_FACES.
    if allow_exact && !exact_tried && within_cap {
        if let Some(exact) = validated_exact(a, b, op, op_id, index_materials, hole_tolerant) {
            return Ok(exact);
        }
    }

    match base {
        Ok(_) => Err(format!(
            "[CHECK] boolean {op:?} failed validation: float solver result is not a clean solid and all fallbacks (perturbation, repair, exact) failed; rescale or split the operation"
        )),
        Err(e) => Err(e),
    }
}

fn validate_manifold_operand(m: &PolyMesh, label: &str) -> Result<(), String> {
    if m.verts.iter().any(|v| !v.is_finite()) {
        return Err(format!(
            "[CHECK] manifold boolean: operand '{label}' contains non-finite vertices"
        ));
    }
    if m.faces.is_empty() {
        return Err(format!(
            "[CHECK] manifold boolean: operand '{label}' is empty"
        ));
    }
    if !super::imesh::mesh_is_pwn(m) {
        return Err(format!(
            "[CHECK] manifold boolean: operand '{label}' is not piecewise-constant winding oriented"
        ));
    }
    let inv = crate::invariants::MeshInvariants::compute(m);
    if !inv.watertight || !inv.consistent_winding || inv.boundary_edges > 0 || inv.non_manifold_edges > 0 {
        return Err(format!(
            "[CHECK] manifold boolean: operand '{label}' is not a closed 2-manifold (boundary={}, non_manifold={})",
            inv.boundary_edges, inv.non_manifold_edges
        ));
    }
    Ok(())
}

/// Boolean with automatic solver selection (see [`BoolSolver::Auto`]).
pub fn boolean_op(
    a: &PolyMesh,
    b: &PolyMesh,
    op: BoolOp,
    b_name: Option<&str>,
    op_id: u32,
) -> Result<PolyMesh, String> {
    boolean_op_opts(a, b, op, b_name, op_id, BoolOptions::default())
}

/// Boolean with explicit hole-tolerance flag (audit B6).
#[allow(dead_code)]
pub fn boolean_op_ex(
    a: &PolyMesh,
    b: &PolyMesh,
    op: BoolOp,
    b_name: Option<&str>,
    op_id: u32,
    hole_tolerant: bool,
) -> Result<PolyMesh, String> {
    boolean_op_opts(
        a,
        b,
        op,
        b_name,
        op_id,
        BoolOptions {
            hole_tolerant,
            ..BoolOptions::default()
        },
    )
}

/// Boolean with explicit solver, material indexing, and hole-tolerance.
pub fn boolean_op_with_solver(
    a: &PolyMesh,
    b: &PolyMesh,
    op: BoolOp,
    b_name: Option<&str>,
    op_id: u32,
    solver: BoolSolver,
    index_materials: bool,
    hole_tolerant: bool,
) -> Result<PolyMesh, String> {
    boolean_op_opts(
        a,
        b,
        op,
        b_name,
        op_id,
        BoolOptions {
            solver,
            index_materials,
            hole_tolerant,
            ..BoolOptions::default()
        },
    )
}

/// Full Blender-parity boolean entry point with [`BoolOptions`] (`solver`,
/// `index_materials`, `hole_tolerant`, `double_threshold`).
pub fn boolean_op_opts(
    a: &PolyMesh,
    b: &PolyMesh,
    op: BoolOp,
    b_name: Option<&str>,
    op_id: u32,
    opts: BoolOptions,
) -> Result<PolyMesh, String> {
    if !opts.double_threshold.is_finite() || opts.double_threshold < 0.0 {
        return Err(format!(
            "[CHECK] boolean: double_threshold must be finite and >= 0 (got {})",
            opts.double_threshold
        ));
    }
    match opts.solver {
        BoolSolver::Auto => boolean_op_impl(
            a,
            b,
            op,
            b_name,
            op_id,
            true,
            opts.index_materials,
            opts.hole_tolerant,
            opts.double_threshold,
        ),
        BoolSolver::Float => boolean_op_impl(
            a,
            b,
            op,
            b_name,
            op_id,
            false,
            opts.index_materials,
            opts.hole_tolerant,
            opts.double_threshold,
        ),
        BoolSolver::Exact => {
            let exact = super::imesh::imesh_boolean_op(
                a,
                b,
                op,
                op_id,
                opts.index_materials,
                opts.hole_tolerant,
            )?;
            let exact = if crate::invariants::MeshInvariants::compute(&exact).degenerate_faces > 0 {
                let (ba, bb) = (a.aabb(), b.aabb());
                let scale = if ba.is_valid() && bb.is_valid() {
                    (ba.max.max(bb.max) - ba.min.min(bb.min)).len().max(1e-6)
                } else {
                    1.0
                };
                try_weld_degenerate(&exact, op, a, b, scale).ok_or_else(|| {
                    "[CHECK] exact boolean: sliver weld failed solid/volume validation".to_string()
                })?
            } else {
                exact
            };
            if clean_and_sound(&exact) && result_volume_sane(op, a, b, &exact) {
                Ok(exact)
            } else {
                Err("[CHECK] exact boolean: result failed solid/volume validation".into())
            }
        }
        BoolSolver::Manifold => {
            validate_manifold_operand(a, "A")?;
            validate_manifold_operand(b, "B")?;
            let exact = super::imesh::imesh_boolean_op(
                a,
                b,
                op,
                op_id,
                opts.index_materials,
                false,
            )?;
            let exact = if crate::invariants::MeshInvariants::compute(&exact).degenerate_faces > 0 {
                let (ba, bb) = (a.aabb(), b.aabb());
                let scale = if ba.is_valid() && bb.is_valid() {
                    (ba.max.max(bb.max) - ba.min.min(bb.min)).len().max(1e-6)
                } else {
                    1.0
                };
                try_weld_degenerate(&exact, op, a, b, scale).ok_or_else(|| {
                    "[CHECK] manifold boolean: result failed degenerate sliver cleanup".to_string()
                })?
            } else {
                exact
            };
            if clean_and_sound(&exact) && result_volume_sane(op, a, b, &exact) {
                Ok(exact)
            } else {
                Err("[CHECK] manifold boolean: result failed 2-manifold or volume validation".into())
            }
        }
    }
}

/// Safety net against a boolean that silently returns operand A untouched (or nothing) although
/// the geometry contradicts it. Only runs when the result looks unchanged or empty, so it is
/// free otherwise.
pub(crate) fn silent_noop_reason(
    a: &PolyMesh,
    b: &PolyMesh,
    op: BoolOp,
    res: &PolyMesh,
) -> Option<String> {
    if a.faces.is_empty() || b.faces.is_empty() {
        return None;
    }
    if res.faces.is_empty() {
        return match op {
            // Everything removed: wrong if some of A lies measurably outside B.
            BoolOp::Difference => surface_sample_decisive(b, a, false).map(|_| {
                "cut: removed the whole part although it extends outside the cutter (boolean failed; rescale or split the operation)".to_string()
            }),
            BoolOp::Intersect => surface_sample_decisive(a, b, true).map(|ratio| {
                format!("intersect: returned nothing although the operands overlap (size ratio {ratio:.1e} is beyond what the boolean tolerance resolves; rescale or split the operation)")
            }),
            BoolOp::Union => None,
        };
    }
    let unchanged = !matches!(op, BoolOp::Intersect)
        && res.verts.len() == a.verts.len()
        && res.faces.len() <= a.faces.len().max(1) * 2
        && {
            let (va, vr) = (a.signed_volume(), res.signed_volume());
            (va - vr).abs() <= 1e-12 * va.abs()
        };
    if !unchanged {
        return None;
    }
    // For cut the evidence is a point of B well inside A; for union, well outside A.
    let want_inside = matches!(op, BoolOp::Difference);
    let ratio = surface_sample_decisive(a, b, want_inside)?;
    let (name, what) = if want_inside {
        (
            "cut",
            "removed no material although the cutter penetrates the part",
        )
    } else {
        (
            "add",
            "added nothing although the tool extends outside the part",
        )
    };
    let pair_hint = diagnose_boolean_pair(a, b, op)
        .map(|h| format!("; {h}"))
        .unwrap_or_default();
    Some(format!(
        "{name}: {what} (part/tool size ratio {ratio:.1e} is beyond what the boolean tolerance resolves; rescale or split the operation){pair_hint}"
    ))
}

/// Unchecked core float CSG boolean with tolerance and inner-perturbation control.
#[expect(
    clippy::too_many_arguments,
    reason = "internal CSG entry point taking normalization, material, perturbation, and tolerance config"
)]
pub(crate) fn boolean_op_unchecked_ex(
    a: &PolyMesh,
    b: &PolyMesh,
    op: BoolOp,
    b_name: Option<&str>,
    op_id: u32,
    index_materials: bool,
    allow_inner_perturb: bool,
    double_threshold: f64,
) -> Result<(PolyMesh, bool), String> {
    let bb_a = a.aabb();
    let bb_b = b.aabb();
    if !bb_a.is_valid() || !bb_b.is_valid() {
        return Ok((match op {
            BoolOp::Union => {
                if bb_a.is_valid() {
                    a.clone()
                } else {
                    b.clone()
                }
            }
            BoolOp::Difference => a.clone(),
            BoolOp::Intersect => PolyMesh::new(),
        }, false));
    }

    let cmin = bb_a.min.min(bb_b.min);
    let cmax = bb_a.max.max(bb_b.max);
    let center = (cmin + cmax) * 0.5;
    let ext = cmax - cmin;
    let scale = ext.x.max(ext.y).max(ext.z).max(1e-9);
    let rel_eps = 1e-5 * scale;

    if !bb_a.overlaps(&bb_b, rel_eps) {
        return Ok((match op {
            BoolOp::Union => {
                let mut out = a.clone();
                out.append_mesh(b);
                out
            }
            BoolOp::Difference => a.clone(),
            BoolOp::Intersect => PolyMesh::new(),
        }, false));
    }

    // The kernel's weld/coplanarity tolerances are absolute in normalized space, so they must
    // be small against the smallest operand feature, not against the combined extent: a 2 mm
    // cutter in a 10 m part normalized to the part would fall below them and be dropped whole.
    // When the extents are far apart, normalize to the thinnest operand dimension instead.
    let feature = {
        let floor = scale * 1e-12;
        let mut f = scale;
        for bb in [&bb_a, &bb_b] {
            let s = bb.size();
            for d in [s.x, s.y, s.z] {
                if d > floor && d < f {
                    f = d;
                }
            }
        }
        f
    };
    let extreme_ratio = scale > BOOL_FEATURE_RATIO * feature;
    let scale = if extreme_ratio {
        (feature * BOOL_FEATURE_RATIO).max(scale / BOOL_MAX_NORM_EXTENT)
    } else {
        scale
    };
    // Normalize both operands around their combined AABB center whenever the geometry is far
    // from unit scale, far from the origin, or has an extreme part/tool feature ratio.
    let needs_norm = !(0.25..=8.0).contains(&scale) || center.len() > 1e3 || extreme_ratio;
    let (an_buf, bn_buf);
    let (a_ref, b_ref): (&PolyMesh, &PolyMesh) = if needs_norm {
        let inv_scale = 1.0 / scale;
        let mut an = a.clone();
        for v in &mut an.verts {
            *v = (*v - center) * inv_scale;
        }
        let mut bn = b.clone();
        for v in &mut bn.verts {
            *v = (*v - center) * inv_scale;
        }
        an_buf = an;
        bn_buf = bn;
        (&an_buf, &bn_buf)
    } else {
        (a, b)
    };

    let unnormalize = |mut m: PolyMesh| -> PolyMesh {
        if needs_norm {
            for v in &mut m.verts {
                *v = *v * scale + center;
            }
        }
        m
    };

    let local_dt = if needs_norm {
        double_threshold / scale
    } else {
        double_threshold
    };
    let tol = BoolTolerances::from_double_threshold(local_dt);
    let tag_str = b_name.map(|n| format!("bool:{n}"));
    let mut prep_a = PreparedCsgA::new(a_ref, b_ref, index_materials);
    let (res, bad0) = prep_a.run_with_tol(b_ref, op, tag_str.as_deref(), op_id, tol);
    if bad0 == 0 && !res.faces.is_empty() {
        return Ok((unnormalize(res), false));
    }
    // A clean empty result is a real answer for cut/intersect (the tool swallows the part, or the
    // operands only touch). Perturbing the tool here would leave a zero-thickness skin behind.
    // `silent_noop_reason` separately rejects an empty result that the geometry contradicts.
    if bad0 == 0 && res.faces.is_empty() && !matches!(op, BoolOp::Union) {
        return Ok((res, false));
    }
    if !allow_inner_perturb {
        return Ok((unnormalize(res), false));
    }

    // Deterministic perturbation retry on grazing curved seams (only reached when exact pass has bad/unoriented edges)
    let perturbations = [
        (
            Vec3::new(1.37e-5, -2.11e-5, 1.73e-5),
            1.0 + 1.9e-5,
            (0.0, 0.0, 0.0),
        ),
        (
            Vec3::new(-2.91e-5, 1.63e-5, -1.49e-5),
            1.0 - 2.3e-5,
            (0.0, 0.0, 0.0),
        ),
        (
            Vec3::new(3.13e-5, 2.71e-5, -2.29e-5),
            1.0 + 3.7e-5,
            (0.013, -0.017, 0.011),
        ),
        (
            Vec3::new(-4.19e-5, -3.53e-5, 2.81e-5),
            1.0 - 4.1e-5,
            (-0.019, 0.014, -0.016),
        ),
    ];
    let mut best = res;
    let mut best_bad = bad0;
    let mut best_perturbed = false;
    let c = b_ref.aabb().center();
    let mut bp = b_ref.clone();
    let w_pivot = if needs_norm { c * scale + center } else { c };

    for (shift, sc, (rx, ry, rz)) in perturbations {
        let rot = if rx != 0.0 || ry != 0.0 || rz != 0.0 {
            Some(Vec3::euler_xyz_deg_matrix(rx, ry, rz))
        } else {
            None
        };
        for (dst, &src) in bp.verts.iter_mut().zip(&b_ref.verts) {
            let mut rel = (src - c) * sc;
            if let Some(ref m) = rot {
                rel = rel.mul_mat3(m);
            }
            *dst = c + rel + shift;
        }
        if !b_ref.surfaces.is_empty() {
            let w_shift = if needs_norm { shift * scale } else { shift };
            bp.surfaces.clear();
            bp.surfaces.reserve(b_ref.surfaces.len());
            for s in &b_ref.surfaces {
                bp.surfaces.push(
                    s.similarity_transformed(w_pivot, sc, rot.as_ref(), w_shift)
                        .unwrap_or(*s),
                );
            }
        }
        let (cand, bad) = prep_a.run_with_tol(&bp, op, tag_str.as_deref(), op_id, tol);
        if bad == 0 && !cand.faces.is_empty() {
            // Audit B4: removed thickness heuristic (2V/area < 5e-4*b_ext + 1e-4) that
            // discarded valid thin results (thin plates, webs) as perturbation artifacts.
            // Clean perturbed candidates are accepted; touching/coincident operands that
            // yield empty results are handled by silent_noop_reason upstream.
            return Ok((unnormalize(cand), true));
        }
        if bad < best_bad {
            best_bad = bad;
            best = cand;
            best_perturbed = true;
        }
    }

    Ok((unnormalize(best), best_perturbed))
}

/// Apply a pairwise-disjoint group of tools in one batch, automatically falling back to
/// binary-split sub-batches (down to sequential cuts) if the combined batch yields any bad edges.
pub(crate) fn apply_disjoint_group(
    a: &PolyMesh,
    group: &[&PolyMesh],
    op: BoolOp,
    b_name: Option<&str>,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if group.is_empty() {
        return Ok(a.clone());
    }
    if group.len() == 1 {
        return boolean_op(a, group[0], op, b_name, op_id);
    }
    let mut merged = group[0].clone();
    for t in &group[1..] {
        merged.append_mesh(t);
    }
    if let Ok(cand) = boolean_op(a, &merged, op, b_name, op_id) {
        if !cand.faces.is_empty()
            && clean_and_sound(&cand)
            && result_volume_sane(op, a, &merged, &cand)
        {
            return Ok(cand);
        }
    }
    // Automatic binary-split fallback so multi-hole batches never fail when sequential cuts pass!
    let mid = group.len() / 2;
    let left = apply_disjoint_group(a, &group[..mid], op, b_name, op_id)?;
    apply_disjoint_group(&left, &group[mid..], op, b_name, op_id)
}

/// Batch boolean of `a` with multiple tool meshes.
/// Pairwise-disjoint tools are chunked (up to 4 tools / 256 faces per pass) into fast BVH boolean
/// passes with automatic binary-split fallback on any grazing seam, while overlapping tools run sequentially.
pub fn boolean_batch(
    a: &PolyMesh,
    tools: &[PolyMesh],
    op: BoolOp,
    b_name: Option<&str>,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if tools.is_empty() {
        return Ok(a.clone());
    }
    if tools.len() == 1 {
        return boolean_op(a, &tools[0], op, b_name, op_id);
    }
    if op == BoolOp::Intersect {
        let mut acc = a.clone();
        for t in tools {
            acc = boolean_op(&acc, t, op, b_name, op_id)?;
        }
        return Ok(acc);
    }
    // Partition tools into bounded pairwise-disjoint batches (keeps 4-hole flanges in 1 pass
    // while preventing 8-20+ hole rows from shattering 2 giant plate triangles with 500+ planes).
    const MAX_BATCH_TOOLS: usize = 4;
    const MAX_BATCH_FACES: usize = 256;
    let target_scale = a.aabb().size().len().max(1e-6);
    let disj_eps = (1e-4_f64).min(1e-4 * target_scale);
    let bbs: Vec<Aabb> = tools.iter().map(|t| t.aabb()).collect();
    let mut used = vec![false; tools.len()];
    let mut acc = a.clone();
    for i in 0..tools.len() {
        if used[i] {
            continue;
        }
        used[i] = true;
        let mut group: Vec<&PolyMesh> = vec![&tools[i]];
        let mut group_faces = tools[i].faces.len();
        let mut batch_bbs = vec![bbs[i]];
        let mut group_bb = bbs[i];
        let mut min_tool_dim = bbs[i].size().len();
        for j in (i + 1)..tools.len() {
            if used[j] || group.len() >= MAX_BATCH_TOOLS {
                continue;
            }
            if group_faces + tools[j].faces.len() > MAX_BATCH_FACES {
                continue;
            }
            if !batch_bbs.iter().any(|bb| bb.overlaps(&bbs[j], disj_eps)) {
                let mut next_bb = group_bb;
                next_bb.include(bbs[j].min);
                next_bb.include(bbs[j].max);
                let next_min = min_tool_dim.min(bbs[j].size().len());
                // Avoid merging tiny tools across a huge span that would defeat extreme_ratio normalization.
                if next_min < 0.04 * next_bb.size().len() {
                    continue;
                }
                group.push(&tools[j]);
                group_faces += tools[j].faces.len();
                batch_bbs.push(bbs[j]);
                group_bb = next_bb;
                min_tool_dim = next_min;
                used[j] = true;
            }
        }
        acc = apply_disjoint_group(&acc, &group, op, b_name, op_id)?;
    }
    Ok(acc)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::primitives::make_box;

    #[test]
    fn perturbation_drift_rejects_material_volume_change() {
        // Audit residual: with dirty operands result_volume_sane cannot
        // bound-check perturbed candidates (operand volumes untrustworthy),
        // so acceptance must fall back to drift vs the unperturbed base.
        let a = make_box(2.0, 2.0, 2.0, 1);
        let b = make_box(2.0, 2.0, 2.0, 1);
        let base = make_box(2.0, 2.0, 2.0, 1); // volume 8
        let near = {
            let mut m = base.clone();
            m.scale(Vec3::new(1.0001, 1.0001, 1.0001));
            m
        };
        assert!(perturbation_drift_sane(&a, &b, &base, &near));
        let far = {
            let mut m = base.clone();
            m.scale(Vec3::new(1.1, 1.1, 1.1));
            m
        };
        assert!(!perturbation_drift_sane(&a, &b, &base, &far));
        let mut nan_mesh = base.clone();
        nan_mesh.verts[0] = Vec3::new(f64::NAN, 0.0, 0.0);
        assert!(!perturbation_drift_sane(&a, &b, &base, &nan_mesh));
    }
}
