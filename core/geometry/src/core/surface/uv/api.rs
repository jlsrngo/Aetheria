//! Public unwrap entry points and the full unwrap pipeline.
//!
//! GEO-04: this PolyMesh-native unwrap/pack pipeline is canonical for
//! BOTH paths by owner decision — the modeling path (Scene ops +
//! `forma_bridge.rs`) calls it directly, and the print-prep path
//! delegates to it through the `conditioning::uv::unwrap_and_pack_uvs`
//! adapter. Conditioning's former vendored packer + `uv_policy` module
//! were retired in favor of this single implementation. See
//! `DOKUMENTASI-GAP-PARITAS-BLENDER.md` Kategori 1.4.
use crate::math::Vec3;
use crate::mesh::PolyMesh;
use crate::uv_policy::{predict_policy_arm_cached, UvPolicy, UV_POLICY_ARMS};
use std::collections::VecDeque;

use super::charts::{
    chart_has_2d_overlap, collect_chart_tris, recompute_uv_stats, segment_charts,
    split_connected_components, subsurf_contour_positions,
};
use super::cuts::{
    generate_cut_candidates, partition_chart_by_cut, SplitOracleCandidate, SplitOracleGroup,
};
use super::lscm::solve_chart_lscm_ex;
use super::minimize::{minimize_stretch_chart, minimize_stretch_slim_chart};
use super::pack::{pack_uvs_with_options, try_pack_maxrects, UvPackOptions};
use super::types::{
    count_non_manifold_edges, validate_unwrap_mesh, Chart, UnwrapOptions, UvMeshPrep, UvStats,
    UvUnwrapMethod,
};

/// Unwrap `mesh` using dihedral angle seam segmentation + LSCM + ARAP + rotating-calipers +
/// multi-strategy MaxRects atlas packing guided by Sculta's 2-stage `int4` decision models.
/// Writes non-overlapping `[0, 1]^2` UV coordinates directly onto `mesh.faces[fi].uvs`.
pub fn unwrap_lscm(mesh: &mut PolyMesh, angle_deg: f64, margin: f32) -> Result<UvStats, String> {
    if mesh.faces.is_empty() || mesh.verts.is_empty() {
        return Err("unwrap: empty mesh".into());
    }
    // Audit REG-N2: validate before UvMeshPrep indexes faces (prep itself
    // would panic on out-of-range indices before the inner check runs).
    validate_unwrap_mesh(mesh)?;
    let prep = UvMeshPrep::new(mesh);
    let arm = predict_policy_arm_cached(
        mesh,
        angle_deg,
        &prep.face_n,
        &prep.face_c,
        &prep.face_a,
        prep.total_area,
        &prep.adj,
    );
    unwrap_lscm_inner(mesh, &prep, angle_deg, margin, UV_POLICY_ARMS[arm], None, None)
}

/// K-MAT1: unwrap with explicit Blender-style controls (manual seams,
/// vertex pins, aspect correction, minimize-stretch polish).
pub fn unwrap_with_options(
    mesh: &mut PolyMesh,
    options: &UnwrapOptions,
) -> Result<UvStats, String> {
    if mesh.faces.is_empty() || mesh.verts.is_empty() {
        return Err("unwrap: empty mesh".into());
    }
    options.validate(mesh.verts.len())?;
    validate_unwrap_mesh(mesh)?;
    if options.method == UvUnwrapMethod::AngleBased {
        return super::abf::unwrap_abf_with_options(mesh, options);
    }
    if options.use_subsurf_data {
        let orig_verts = mesh.verts.clone();
        mesh.verts = subsurf_contour_positions(mesh);
        let sub_opts = UnwrapOptions {
            use_subsurf_data: false,
            ..options.clone()
        };
        let res = unwrap_with_options(mesh, &sub_opts);
        mesh.verts = orig_verts;
        return res.map(|st| recompute_uv_stats(mesh, st.charts));
    }
    let prep = UvMeshPrep::new(mesh);
    let arm = predict_policy_arm_cached(
        mesh,
        options.angle_deg,
        &prep.face_n,
        &prep.face_c,
        &prep.face_a,
        prep.total_area,
        &prep.adj,
    );
    unwrap_lscm_inner(
        mesh,
        &prep,
        options.angle_deg,
        options.margin,
        UV_POLICY_ARMS[arm],
        None,
        Some(options.clone()),
    )
}

/// Unwrap `mesh` with an explicit `UvPolicy` (used by `unwrap_lscm` and offline policy evaluation).
pub fn unwrap_lscm_with_policy(
    mesh: &mut PolyMesh,
    angle_deg: f64,
    margin: f32,
    policy: UvPolicy,
) -> Result<UvStats, String> {
    if mesh.faces.is_empty() || mesh.verts.is_empty() {
        return Err("unwrap: empty mesh".into());
    }
    validate_unwrap_mesh(mesh)?;
    let prep = UvMeshPrep::new(mesh);
    unwrap_lscm_inner(mesh, &prep, angle_deg, margin, policy, None, None)
}

/// Collect exact 28-cut ground-truth split groups across Pass 1 concave charts on `mesh`
/// (used offline to train the tiny `int4` `UvSplitNet` pre-ranker).
pub fn collect_split_oracle_groups(
    mesh: &PolyMesh,
    angle_deg: f64,
    margin: f32,
    policy: UvPolicy,
) -> Vec<SplitOracleGroup> {
    if mesh.faces.is_empty() || mesh.verts.is_empty() {
        return Vec::new();
    }
    let mut clone = mesh.clone();
    let prep = UvMeshPrep::new(&clone);
    let mut groups = Vec::new();
    let _ = unwrap_lscm_inner(
        &mut clone,
        &prep,
        angle_deg,
        margin,
        policy,
        Some(&mut groups),
        None,
    );
    groups
}

fn unwrap_lscm_inner(
    mesh: &mut PolyMesh,
    prep: &UvMeshPrep,
    angle_deg: f64,
    margin: f32,
    policy: UvPolicy,
    mut oracle_out: Option<&mut Vec<SplitOracleGroup>>,
    opts: Option<UnwrapOptions>,
) -> Result<UvStats, String> {
    validate_unwrap_mesh(mesh)?;
    let mut combined_seams: std::collections::BTreeSet<(usize, usize)> =
        mesh.uv_seams.iter().copied().collect();
    if let Some(o) = &opts {
        combined_seams.extend(o.seams.iter().copied());
    }
    let seams_ref = &combined_seams;
    let no_pins = std::collections::BTreeSet::new();
    let pins_ref: &std::collections::BTreeSet<usize> =
        opts.as_ref().map(|o| &o.pinned_verts).unwrap_or(&no_pins);
    // Audit E9 residual: plain unwrap_lscm (opts None) previously
    // defaulted fill_holes to false; Blender's Fill Holes defaults
    // true (node_geo_uv_unwrap), matching UnwrapOptions::default.
    let fill_holes = opts.as_ref().map_or(true, |o| o.fill_holes);
    let cos_angle = angle_deg.clamp(5.0, 179.0).to_radians().cos();
    let seed_dot_min = if angle_deg >= 179.0 {
        -1.0
    } else {
        cos_angle.min(policy.seed_dot_min)
    };
    let chart_face_lists = segment_charts(
        mesh,
        prep,
        angle_deg,
        seed_dot_min,
        policy.absorb_small,
        seams_ref,
    );
    let face_nbrs = &prep.face_nbrs;
    let total_mesh_area = prep.total_area;

    // Pass 1: Zero-inversion repair + recursive concave/hollow chart bisection.
    let mut charts: Vec<Chart> = Vec::with_capacity(chart_face_lists.len() + 16);
    let mut pending: VecDeque<(Vec<usize>, usize)> =
        chart_face_lists.into_iter().map(|fl| (fl, 0)).collect();
    let split_fill_thresh: f64 = policy.split_fill_thresh;
    let split_min_faces: usize = policy.split_min_faces;
    let split_gain_ratio: f64 = policy.split_gain_ratio;
    let split_max_depth: usize = policy.split_max_depth;
    let waste_frac: f64 = policy.waste_frac;
    let min_child_faces: usize = if split_min_faces <= 4 { 1 } else { 2 };
    let inv_max_depth: usize = 10;
    while let Some((fl, depth)) = pending.pop_front() {
        let ch = solve_chart_lscm_ex(mesh, &fl, pins_ref, fill_holes);
        let ch_has_overlap = if ch.bad_tris == 0 && fl.len() >= 2 && depth < inv_max_depth {
            let tris = collect_chart_tris(mesh, &ch);
            chart_has_2d_overlap(&tris, &ch.uvs, true)
        } else {
            false
        };

        // Priority 1: eliminate any inverted, collapsed, or self-overlapping UV triangles (`E9`)
        if (ch.bad_tris > 0 || ch_has_overlap) && fl.len() >= 2 && depth < inv_max_depth {
            let mut bad_faces = Vec::new();
            let mut good_faces = Vec::new();
            for (lfi, &fi) in ch.faces.iter().enumerate() {
                let lv = &ch.face_local_verts[lfi];
                let fv = &mesh.faces[fi].verts;
                let mut face_bad = false;
                for [ca, cb, cc] in mesh.triangulate_face_corners(fi) {
                    let a3 = 0.5
                        * (mesh.verts[fv[cb]] - mesh.verts[fv[ca]])
                            .cross(mesh.verts[fv[cc]] - mesh.verts[fv[ca]])
                            .len();
                    let (a, b, c) = (lv[ca], lv[cb], lv[cc]);
                    let sa = 0.5
                        * ((ch.uvs[b][0] - ch.uvs[a][0]) * (ch.uvs[c][1] - ch.uvs[a][1])
                            - (ch.uvs[c][0] - ch.uvs[a][0]) * (ch.uvs[b][1] - ch.uvs[a][1]));
                    if a3 <= 1e-12 {
                        if !sa.is_finite() || sa < -1e-12 {
                            face_bad = true;
                            break;
                        }
                        continue;
                    }
                    if !sa.is_finite() || sa <= 1e-6 * a3 {
                        face_bad = true;
                        break;
                    }
                }
                if face_bad {
                    bad_faces.push(fi);
                } else {
                    good_faces.push(fi);
                }
            }
            let halves = if !bad_faces.is_empty() && !good_faces.is_empty() {
                [good_faces, bad_faces]
            } else {
                // Split along the longest 3D bounding-box axis (or mid-index fallback)
                let mut a_faces = Vec::new();
                let mut b_faces = Vec::new();
                let mut bb_min = Vec3::splat(f64::INFINITY);
                let mut bb_max = Vec3::splat(f64::NEG_INFINITY);
                for &fi in &fl {
                    let c = mesh.face_centroid(fi);
                    bb_min = bb_min.min(c);
                    bb_max = bb_max.max(c);
                }
                let ext = bb_max - bb_min;
                let axis = if ext.x >= ext.y && ext.x >= ext.z {
                    0
                } else if ext.y >= ext.z {
                    1
                } else {
                    2
                };
                let mid = 0.5 * (bb_min.to_array()[axis] + bb_max.to_array()[axis]);
                for &fi in &fl {
                    if mesh.face_centroid(fi).to_array()[axis] <= mid {
                        a_faces.push(fi);
                    } else {
                        b_faces.push(fi);
                    }
                }
                if a_faces.is_empty() || b_faces.is_empty() {
                    let half = fl.len() / 2;
                    a_faces = fl[..half].to_vec();
                    b_faces = fl[half..].to_vec();
                }
                [a_faces, b_faces]
            };
            for half in halves {
                for comp in split_connected_components(&half, face_nbrs) {
                    pending.push_back((comp, depth + 1));
                }
            }
            continue;
        }

        // Priority 2: bisect hollow/concave charts that waste significant atlas area
        // Uses 28-cut (`U / V / +45° / -45° × 7 fracs`) pre-ranking via `score_split_cut`,
        // running exact LSCM only on the Top-3 ranked cuts (3.3× fewer solves than brute-force!).
        let ch_bb = (ch.w * ch.h).max(1e-9);
        let area3: f64 = ch.faces.iter().map(|&fi| prep.face_a[fi]).sum();
        let fill = area3 / ch_bb;
        let waste_significant = (ch_bb - area3) > waste_frac * total_mesh_area.max(1e-6);
        if depth < split_max_depth
            && fl.len() >= split_min_faces
            && fill < split_fill_thresh
            && waste_significant
        {
            let mut best_children: Option<(f64, Vec<Vec<usize>>)> = None;
            let split_pad_weight: f64 = 0.0050;
            let mut cands = generate_cut_candidates(
                &ch,
                &prep.face_a,
                ch_bb,
                area3,
                fill,
                depth,
                min_child_faces,
            );
            cands.sort_by_key(|a| std::cmp::Reverse(a.score));

            let eval_limit = if oracle_out.is_some() {
                cands.len()
            } else {
                cands.len().min(3)
            };
            let mut oracle_cands = if oracle_out.is_some() {
                Vec::with_capacity(eval_limit)
            } else {
                Vec::new()
            };

            for cand in cands.iter().take(eval_limit) {
                let (a_faces, b_faces) = partition_chart_by_cut(&ch, cand.axis, cand.cut_val);
                if a_faces.len() < min_child_faces || b_faces.len() < min_child_faces {
                    continue;
                }
                let mut comps = Vec::new();
                let mut sum_bb = 0.0;
                let mut any_bad = false;
                for half in [a_faces, b_faces] {
                    for comp in split_connected_components(&half, face_nbrs) {
                        let sub = solve_chart_lscm_ex(mesh, &comp, pins_ref, fill_holes);
                        if sub.bad_tris > 0 {
                            any_bad = true;
                            break;
                        }
                        let p = split_pad_weight * ch.w.max(ch.h);
                        sum_bb += (sub.w + p) * (sub.h + p);
                        comps.push(comp);
                    }
                    if any_bad {
                        break;
                    }
                }
                if oracle_out.is_some() {
                    let exact_gain = if any_bad {
                        -1.0
                    } else {
                        ((ch_bb - sum_bb) / ch_bb).clamp(-1.0, 1.0)
                    };
                    oracle_cands.push(SplitOracleCandidate {
                        feats: cand.feats,
                        exact_gain,
                    });
                }
                let better = match &best_children {
                    None => true,
                    Some((b, _)) => sum_bb < *b,
                };
                if !any_bad && sum_bb < ch_bb * split_gain_ratio && better {
                    best_children = Some((sum_bb, comps));
                }
            }
            if let Some(out) = oracle_out.as_deref_mut() {
                if oracle_cands.len() >= 4 {
                    out.push(SplitOracleGroup {
                        candidates: oracle_cands,
                    });
                }
            }
            if let Some((_, comps)) = best_children {
                for comp in comps {
                    pending.push_back((comp, depth + 1));
                }
                continue;
            }
        }
        charts.push(ch);
    }

    // Pass 2: Bisect ultra-elongated multi-face strips whose length forces the square UV atlas
    // to bloat far beyond `sqrt(total_mesh_area)` (e.g., long rails, beams, trim strips).
    let target_max_side = (total_mesh_area.sqrt() * policy.target_max_side_mult).max(1e-4);
    let mut final_charts: Vec<Chart> = Vec::with_capacity(charts.len() + 16);
    let mut long_queue: VecDeque<(Chart, usize)> = charts.into_iter().map(|c| (c, 0)).collect();
    while let Some((ch, depth)) = long_queue.pop_front() {
        let max_side = ch.w.max(ch.h);
        if depth < policy.strip_max_depth && ch.faces.len() >= 2 && max_side > target_max_side {
            let split_u = ch.w >= ch.h;
            let span = if split_u { ch.w } else { ch.h };
            let mut best_split: Option<(f64, Vec<Chart>)> = None;
            for &frac in &[0.50f64, 0.40, 0.60, 0.30, 0.70] {
                let cut = span * frac;
                let mut a_faces = Vec::new();
                let mut b_faces = Vec::new();
                for (lfi, &fi) in ch.faces.iter().enumerate() {
                    let lv = &ch.face_local_verts[lfi];
                    let avg = lv
                        .iter()
                        .map(|&v| if split_u { ch.uvs[v][0] } else { ch.uvs[v][1] })
                        .sum::<f64>()
                        / (lv.len().max(1) as f64);
                    if avg <= cut {
                        a_faces.push(fi);
                    } else {
                        b_faces.push(fi);
                    }
                }
                if a_faces.is_empty() || b_faces.is_empty() {
                    continue;
                }
                let mut subs = Vec::new();
                let mut worst_side = 0.0f64;
                let mut ok = true;
                for half in [a_faces, b_faces] {
                    for comp in split_connected_components(&half, face_nbrs) {
                        let sub = solve_chart_lscm_ex(mesh, &comp, pins_ref, fill_holes);
                        if sub.bad_tris > ch.bad_tris {
                            ok = false;
                            break;
                        }
                        worst_side = worst_side.max(sub.w.max(sub.h));
                        subs.push(sub);
                    }
                    if !ok {
                        break;
                    }
                }
                let better = match &best_split {
                    None => true,
                    Some((b, _)) => worst_side < *b,
                };
                if ok && worst_side < max_side * policy.strip_gain_ratio && better {
                    best_split = Some((worst_side, subs));
                }
            }
            if let Some((_, subs)) = best_split {
                for sub in subs {
                    long_queue.push_back((sub, depth + 1));
                }
                continue;
            }
        }
        final_charts.push(ch);
    }
    let mut charts = final_charts;

    // K-MAT1 post stages: Blender minimize-stretch polish (pins held fixed)
    // and non-square image aspect correction, both before atlas packing.
    if let Some(o) = &opts {
        if o.method == UvUnwrapMethod::MinimumStretch || o.minimize_stretch_iterations > 0 {
            for ch in charts.iter_mut() {
                let mut local_to_global = vec![usize::MAX; ch.uvs.len()];
                let mut tris: Vec<[usize; 3]> = Vec::new();
                for (lfi, &fi) in ch.faces.iter().enumerate() {
                    let lv = &ch.face_local_verts[lfi];
                    for (c, &lvi) in lv.iter().enumerate() {
                        local_to_global[lvi] = mesh.faces[fi].verts[c];
                    }
                    for [ca, cb, cc] in mesh.triangulate_face_corners(fi) {
                        tris.push([lv[ca], lv[cb], lv[cc]]);
                    }
                }
                if local_to_global.iter().any(|&g| g == usize::MAX) {
                    continue;
                }
                let pinned_mask: Vec<bool> = local_to_global
                    .iter()
                    .map(|g| o.pinned_verts.contains(g))
                    .collect();
                if o.method == UvUnwrapMethod::MinimumStretch {
                    let slim_iters = o.minimize_stretch_iterations.max(8);
                    minimize_stretch_slim_chart(
                        mesh,
                        &local_to_global,
                        &tris,
                        &mut ch.uvs,
                        &pinned_mask,
                        slim_iters,
                    );
                } else {
                    for it in 0..o.minimize_stretch_iterations {
                        minimize_stretch_chart(
                            mesh,
                            &local_to_global,
                            &tris,
                            &mut ch.uvs,
                            &pinned_mask,
                            0x4D4154 ^ (it as u64).wrapping_mul(0x100_0000_01B3),
                        );
                    }
                }
                // Re-derive the packing bbox after the polish moved verts.
                let mut mn = [f64::INFINITY; 2];
                let mut mx = [f64::NEG_INFINITY; 2];
                for uv in &ch.uvs {
                    mn[0] = mn[0].min(uv[0]);
                    mn[1] = mn[1].min(uv[1]);
                    mx[0] = mx[0].max(uv[0]);
                    mx[1] = mx[1].max(uv[1]);
                }
                if mn[0].is_finite() {
                    ch.w = (mx[0] - mn[0]).max(1e-9);
                    ch.h = (mx[1] - mn[1]).max(1e-9);
                }
            }
        }
        if o.correct_aspect && (o.image_aspect - 1.0).abs() > 1e-12 {
            for ch in charts.iter_mut() {
                for uv in ch.uvs.iter_mut() {
                    uv[0] *= o.image_aspect;
                }
                ch.w *= o.image_aspect;
            }
        }
    }

    let sizes: Vec<(f64, f64)> = charts.iter().map(|c| (c.w, c.h)).collect();
    let total_rect_area: f64 = sizes.iter().map(|(w, h)| w * h).sum();
    let max_dim: f64 = sizes.iter().map(|(w, h)| w.max(*h)).fold(0.0, f64::max);
    // Guard NaN/non-finite margins and cap fractional margin so N * m_frac^2 <= 0.45,
    // guaranteeing finite-bin packing feasibility even for >400 charts.
    let mut m_frac = UnwrapOptions::clamp_margin(margin);
    if !sizes.is_empty() && m_frac > 0.0 {
        let max_feasible = (0.45 / sizes.len() as f64).sqrt();
        if m_frac > max_feasible {
            m_frac = max_feasible;
        }
    }

    // Multi-strategy MaxRects binary search
    let mut lo = total_rect_area.sqrt().max(max_dim) * 0.96;
    let mut hi = (total_rect_area.sqrt() * 2.5).max(max_dim * 2.0) + 1e-4;
    let mut grow_steps = 0usize;
    while try_pack_maxrects(&sizes, hi, hi * m_frac, &policy).is_none() {
        hi *= 1.5;
        grow_steps += 1;
        if !hi.is_finite() || grow_steps >= 64 {
            // Fall back to zero padding with a guaranteed finite shelf bound
            m_frac = 0.0;
            hi = (sizes.iter().map(|(w, h)| w.max(*h)).sum::<f64>()).max(1e-3) * 1.1;
            break;
        }
    }
    // Pack with `bin + pad` virtual space so outer edges don't waste an extra full margin,
    // while keeping strict >= margin separation between every pair of islands!
    let mut mr_pack = try_pack_maxrects(&sizes, hi + hi * m_frac, hi * m_frac, &policy)
        .or_else(|| {
            m_frac = 0.0;
            let safe_hi = (sizes.iter().map(|(w, h)| w.max(*h)).sum::<f64>()).max(1e-3) * 1.1;
            hi = safe_hi;
            try_pack_maxrects(&sizes, safe_hi, 0.0, &policy)
        })
        .unwrap_or_else(|| {
            // Ultimate non-panicking strip fallback
            let mut x = 0.0;
            let mut out = Vec::with_capacity(sizes.len());
            for &(w, _h) in &sizes {
                out.push((x, 0.0, false));
                x += w;
            }
            hi = x.max(max_dim).max(1e-4);
            out
        });
    let mut best_bin = hi;
    for _ in 0..16 {
        let mid = 0.5 * (lo + hi);
        let pad = mid * m_frac;
        if let Some(p) = try_pack_maxrects(&sizes, mid + pad, pad, &policy) {
            // Verify all placed islands fit within [0, mid] after removing outer half-pad
            let ok = p.iter().enumerate().all(|(i, &(x, y, rot))| {
                let (w, h) = if rot {
                    (sizes[i].1, sizes[i].0)
                } else {
                    sizes[i]
                };
                let nx = x - pad * 0.5;
                let ny = y - pad * 0.5;
                nx >= -1e-9 && ny >= -1e-9 && nx + w <= mid + 1e-6 && ny + h <= mid + 1e-6
            });
            if ok {
                mr_pack = p
                    .into_iter()
                    .map(|(x, y, rot)| ((x - pad * 0.5).max(0.0), (y - pad * 0.5).max(0.0), rot))
                    .collect();
                best_bin = mid;
                hi = mid;
            } else {
                lo = mid;
            }
        } else {
            lo = mid;
        }
    }
    let best_pack: Vec<(f64, f64, u8)> = mr_pack
        .into_iter()
        .map(|(x, y, rot)| (x, y, if rot { 1 } else { 0 }))
        .collect();

    let inv_bin = 1.0 / best_bin.max(1e-9);
    let mut total_uv_area = 0.0f64;
    let mut stretch_sum = 0.0f64;
    let mut max_stretch = 1.0f64;
    let mut tri_cnt = 0usize;
    let mut inverted_tris = 0usize;
    let mut density_sum = 0.0f64;
    let mut density_sq_sum = 0.0f64;
    let mut density_w_sum = 0.0f64;

    for (ci, chart) in charts.iter().enumerate() {
        let (ox, oy, rot) = best_pack[ci];
        let mut packed_uv: Vec<[f32; 2]> = Vec::with_capacity(chart.uvs.len());
        for &[u, v] in &chart.uvs {
            let (ru, rv) = match rot {
                0 => (u, v),
                1 => (v, chart.w - u),
                2 => (chart.w - u, chart.h - v),
                _ => (chart.h - v, u),
            };
            // K-MAT1/Blender `uv_parametrizer_pack`: after packing in
            // aspect-scaled space, final UVs scale x by `aspect_y` (= h/w),
            // so a 2:1 image yields u in [0, 0.5] with square texels.
            let aspect_post = match &opts {
                Some(o) if o.correct_aspect && (o.image_aspect - 1.0).abs() > 1e-12 => {
                    1.0 / o.image_aspect
                }
                _ => 1.0,
            };
            let pu = (((ox + ru) * inv_bin).clamp(0.0, 1.0) * aspect_post) as f32;
            let pv = ((oy + rv) * inv_bin).clamp(0.0, 1.0) as f32;
            packed_uv.push([pu, pv]);
        }
        for (local_fi, &fi) in chart.faces.iter().enumerate() {
            let lv = &chart.face_local_verts[local_fi];
            let face_uvs: Vec<[f32; 2]> = lv.iter().map(|&lvi| packed_uv[lvi]).collect();
            // Compute UV area, conformal stretch, and texel-density CV metrics
            for [ca, cb, cc] in mesh.triangulate_face_corners(fi) {
                let ua = face_uvs[ca];
                let ub = face_uvs[cb];
                let uc = face_uvs[cc];
                let signed_a = 0.5
                    * ((ub[0] - ua[0]) as f64 * (uc[1] - ua[1]) as f64
                        - (uc[0] - ua[0]) as f64 * (ub[1] - ua[1]) as f64);
                if signed_a < -1e-10 {
                    inverted_tris += 1;
                }
                let uv_a = signed_a.abs();
                total_uv_area += uv_a;
                let va = mesh.verts[mesh.faces[fi].verts[ca]];
                let vb = mesh.verts[mesh.faces[fi].verts[cb]];
                let vc = mesh.verts[mesh.faces[fi].verts[cc]];
                let a3 = 0.5 * (vb - va).cross(vc - va).len();
                if a3 > 1e-12 && uv_a > 1e-12 {
                    let rho = (uv_a / a3).sqrt();
                    density_sum += a3 * rho;
                    density_sq_sum += a3 * rho * rho;
                    density_w_sum += a3;
                    // Conformal stretch via ratio of singular values (L2 stretch proxy)
                    let e1_3 = (vb - va).len_sq();
                    let e2_3 = (vc - va).len_sq();
                    let e3_3 = (vc - vb).len_sq();
                    let e1_2 = ((ub[0] - ua[0]) as f64).powi(2) + ((ub[1] - ua[1]) as f64).powi(2);
                    let e2_2 = ((uc[0] - ua[0]) as f64).powi(2) + ((uc[1] - ua[1]) as f64).powi(2);
                    let e3_2 = ((uc[0] - ub[0]) as f64).powi(2) + ((uc[1] - ub[1]) as f64).powi(2);
                    let q3 = (e1_3 + e2_3 + e3_3) / (4.0 * 3.0f64.sqrt() * a3);
                    let q2 = (e1_2 + e2_2 + e3_2) / (4.0 * 3.0f64.sqrt() * uv_a);
                    let ratio = (q2 / q3.max(1e-9)).max(q3 / q2.max(1e-9)).clamp(1.0, 20.0);
                    stretch_sum += ratio;
                    max_stretch = max_stretch.max(ratio);
                    tri_cnt += 1;
                }
            }
            mesh.faces[fi].uvs = face_uvs;
        }
    }

    // Audit E10: reject NaN UVs from solver failures (Blender zeros them + returns false).
    for f in &mesh.faces {
        for uv in &f.uvs {
            if !uv[0].is_finite() || !uv[1].is_finite() {
                return Err("[CHECK] unwrap produced non-finite UV coordinates (degenerate/singular chart)".into());
            }
        }
    }

    if let Some(o) = &opts {
        if o.udim_tiles > 1 || (o.rotation_step_deg - 90.0).abs() > 1e-6 {
            let p_opts = UvPackOptions {
                margin,
                rotation_step_deg: o.rotation_step_deg,
                lock_pinned: false,
                udim_tiles: o.udim_tiles,
            };
            return pack_uvs_with_options(mesh, &p_opts, Some(&o.pinned_verts));
        }
    }

    let texel_cv = if density_w_sum > 1e-12 && density_sum > 1e-12 {
        let mean_rho = density_sum / density_w_sum;
        let var_rho = (density_sq_sum / density_w_sum - mean_rho * mean_rho).max(0.0);
        var_rho.sqrt() / mean_rho
    } else {
        0.0
    };

    Ok(UvStats {
        charts: charts.len(),
        utilization: total_uv_area.clamp(0.0, 1.0),
        mean_stretch: if tri_cnt > 0 {
            stretch_sum / (tri_cnt as f64)
        } else {
            1.0
        },
        max_stretch,
        inverted_tris,
        texel_cv,
        non_manifold_edges: count_non_manifold_edges(mesh),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::primitives::{make_box, make_sphere};
    use super::super::pack::{pack_uvs_with_options, UvPackOptions};

    #[test]
    fn unwrap_minimum_stretch_slim_udim_and_pack_lock_pinned() {
        // E15: UvUnwrapMethod::MinimumStretch runs SLIM solver cleanly without flips.
        let mut sphere = make_sphere(1.0, 12, 8, 1);
        let opts = UnwrapOptions {
            method: UvUnwrapMethod::MinimumStretch,
            angle_deg: 66.0,
            minimize_stretch_iterations: 8,
            ..Default::default()
        };
        let st = unwrap_with_options(&mut sphere, &opts).expect("SLIM unwrap");
        assert_eq!(st.inverted_tris, 0);
        assert!(st.utilization > 0.1 && st.mean_stretch >= 1.0);

        // E13: udim_tiles = 2 distributes cube faces across tiles 1001 and 1002.
        let mut cube = make_box(2.0, 2.0, 2.0, 1);
        let udim_opts = UnwrapOptions {
            angle_deg: 45.0,
            udim_tiles: 2,
            margin: 0.02,
            ..Default::default()
        };
        unwrap_with_options(&mut cube, &udim_opts).expect("UDIM unwrap");
        assert!(
            cube.faces.iter().flat_map(|f| f.uvs.iter()).any(|uv| uv[0] >= 1.0),
            "E13: udim_tiles=2 must place some islands in second UDIM tile (u >= 1.0)"
        );

        // E13: lock_pinned keeps pinned island immobile during re-pack.
        let mut two_quads = PolyMesh::new();
        for &(x, y, z) in &[
            (0.0, 0.0, 0.0), (1.0, 0.0, 0.0), (1.0, 1.0, 0.0), (0.0, 1.0, 0.0),
            (0.0, 0.0, 2.0), (1.0, 0.0, 2.0), (1.0, 1.0, 2.0), (0.0, 1.0, 2.0),
        ] {
            two_quads.add_vert(Vec3::new(x, y, z));
        }
        let mut f0 = crate::mesh::Face::new(smallvec::smallvec![0, 1, 2, 3], 1, 0);
        f0.uvs = vec![[0.05, 0.05], [0.25, 0.05], [0.25, 0.25], [0.05, 0.25]];
        let mut f1 = crate::mesh::Face::new(smallvec::smallvec![4, 5, 6, 7], 1, 0);
        f1.uvs = vec![[0.10, 0.10], [0.40, 0.10], [0.40, 0.40], [0.10, 0.40]];
        two_quads.faces.push(f0);
        two_quads.faces.push(f1);
        let pinned_before = two_quads.faces[0].uvs.clone();
        let mut pins = std::collections::BTreeSet::new();
        pins.insert(0);
        pack_uvs_with_options(
            &mut two_quads,
            &UvPackOptions {
                margin: 0.02,
                rotation_step_deg: 45.0,
                lock_pinned: true,
                udim_tiles: 1,
            },
            Some(&pins),
        )
        .expect("pack lock_pinned");
        assert_eq!(two_quads.faces[0].uvs, pinned_before, "E13: pinned island must stay fixed");
        assert!(super::super::edit::select_overlap(&two_quads).is_empty(), "E13: unlocked island avoids locked island");
    }

    #[test]
    fn chart_has_2d_overlap_detects_bow_overlap_with_positive_areas() {
        // E9: positive-area triangles crossing in 2D UV space are caught by chart_has_2d_overlap.
        let tris = [[0, 1, 2], [3, 4, 5]];
        let uvs = [
            [0.0, 0.0], [2.0, 0.0], [1.0, 2.0],
            [0.0, 1.0], [2.0, 1.0], [1.0, -1.0],
        ];
        assert!(chart_has_2d_overlap(&tris, &uvs, true));
    }
}
