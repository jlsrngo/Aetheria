//! MaxRects atlas packing heuristics (rotating calipers orientation).
use crate::uv_policy::UvPolicy;

#[derive(Clone, Copy)]
pub(crate) struct Rect {
    pub(crate) x: f64,
    pub(crate) y: f64,
    pub(crate) w: f64,
    pub(crate) h: f64,
}

#[derive(Clone, Copy)]
pub(crate) enum PackHeuristic {
    Bssf, // Best Short Side Fit
    Blsf, // Best Long Side Fit
    Baf,  // Best Area Fit
    Bl,   // Bottom-Left
    Cp,   // Contact Point (maximizes touching perimeter!)
}

/// Try packing rectangles into `[0, bin] x [0, bin]` using a specific sort order + MaxRects heuristic.
fn try_pack_single(
    sizes: &[(f64, f64)],
    order: &[usize],
    heur: PackHeuristic,
    bin: f64,
    pad: f64,
) -> Option<Vec<(f64, f64, bool)>> {
    let mut free = vec![Rect {
        x: 0.0,
        y: 0.0,
        w: bin,
        h: bin,
    }];
    let mut placed = vec![(0.0, 0.0, false); sizes.len()];
    let mut used: Vec<Rect> = if matches!(heur, PackHeuristic::Cp) {
        Vec::with_capacity(sizes.len())
    } else {
        Vec::new()
    };

    for &idx in order {
        let rw = sizes[idx].0 + pad;
        let rh = sizes[idx].1 + pad;
        let mut best_p1 = f64::INFINITY;
        let mut best_p2 = f64::INFINITY;
        let mut best_pos: Option<(f64, f64, f64, f64, bool)> = None;

        for fr in &free {
            for &(cand_w, cand_h, rot) in &[(rw, rh, false), (rh, rw, true)] {
                if cand_w <= fr.w + 1e-9 && cand_h <= fr.h + 1e-9 {
                    let (p1, p2) = match heur {
                        PackHeuristic::Bssf => (
                            (fr.w - cand_w).min(fr.h - cand_h),
                            (fr.w - cand_w).max(fr.h - cand_h),
                        ),
                        PackHeuristic::Blsf => (
                            (fr.w - cand_w).max(fr.h - cand_h),
                            (fr.w - cand_w).min(fr.h - cand_h),
                        ),
                        PackHeuristic::Baf => (
                            fr.w * fr.h - cand_w * cand_h,
                            (fr.w - cand_w).min(fr.h - cand_h),
                        ),
                        PackHeuristic::Bl => (fr.y + cand_h, fr.x),
                        PackHeuristic::Cp => {
                            let mut contact = 0.0f64;
                            if fr.x < 1e-6 || (fr.x + cand_w - bin).abs() < 1e-6 {
                                contact += cand_h;
                            }
                            if fr.y < 1e-6 || (fr.y + cand_h - bin).abs() < 1e-6 {
                                contact += cand_w;
                            }
                            for u in &used {
                                if (u.x - (fr.x + cand_w)).abs() < 1e-5
                                    || (u.x + u.w - fr.x).abs() < 1e-5
                                {
                                    let ov = (u.y + u.h).min(fr.y + cand_h) - u.y.max(fr.y);
                                    if ov > 0.0 {
                                        contact += ov;
                                    }
                                }
                                if (u.y - (fr.y + cand_h)).abs() < 1e-5
                                    || (u.y + u.h - fr.y).abs() < 1e-5
                                {
                                    let ov = (u.x + u.w).min(fr.x + cand_w) - u.x.max(fr.x);
                                    if ov > 0.0 {
                                        contact += ov;
                                    }
                                }
                            }
                            (-contact, (fr.w - cand_w).min(fr.h - cand_h))
                        }
                    };
                    if p1 < best_p1 - 1e-9 || ((p1 - best_p1).abs() <= 1e-9 && p2 < best_p2) {
                        best_p1 = p1;
                        best_p2 = p2;
                        best_pos = Some((fr.x, fr.y, cand_w, cand_h, rot));
                    }
                }
            }
        }

        let (px, py, pw, ph, rot) = best_pos?;
        placed[idx] = (px + pad * 0.5, py + pad * 0.5, rot);
        if matches!(heur, PackHeuristic::Cp) {
            used.push(Rect {
                x: px,
                y: py,
                w: pw,
                h: ph,
            });
        }

        let mut next_free: Vec<Rect> = Vec::with_capacity(free.len() + 4);
        for fr in &free {
            if px >= fr.x + fr.w - 1e-9
                || px + pw <= fr.x + 1e-9
                || py >= fr.y + fr.h - 1e-9
                || py + ph <= fr.y + 1e-9
            {
                next_free.push(*fr);
                continue;
            }
            if px > fr.x + 1e-9 {
                next_free.push(Rect {
                    x: fr.x,
                    y: fr.y,
                    w: px - fr.x,
                    h: fr.h,
                });
            }
            if px + pw < fr.x + fr.w - 1e-9 {
                next_free.push(Rect {
                    x: px + pw,
                    y: fr.y,
                    w: (fr.x + fr.w) - (px + pw),
                    h: fr.h,
                });
            }
            if py > fr.y + 1e-9 {
                next_free.push(Rect {
                    x: fr.x,
                    y: fr.y,
                    w: fr.w,
                    h: py - fr.y,
                });
            }
            if py + ph < fr.y + fr.h - 1e-9 {
                next_free.push(Rect {
                    x: fr.x,
                    y: py + ph,
                    w: fr.w,
                    h: (fr.y + fr.h) - (py + ph),
                });
            }
        }
        let mut pruned: Vec<Rect> = Vec::with_capacity(next_free.len());
        for i in 0..next_free.len() {
            let a = next_free[i];
            if a.w < 1e-6 || a.h < 1e-6 {
                continue;
            }
            let mut contained = false;
            for (j, &b) in next_free.iter().enumerate() {
                if i == j {
                    continue;
                }
                if a.x >= b.x - 1e-9
                    && a.y >= b.y - 1e-9
                    && a.x + a.w <= b.x + b.w + 1e-9
                    && a.y + a.h <= b.y + b.h + 1e-9
                {
                    contained = true;
                    break;
                }
            }
            if !contained {
                pruned.push(a);
            }
        }
        free = pruned;
    }
    Some(placed)
}

/// Multi-strategy MaxRects packer: tries the policy's predicted `(sort, heuristic)` first,
/// then falls back across 6 sort orders × 4 fast heuristics + ContactPoint + 2-opt swaps.
pub(crate) fn try_pack_maxrects(
    sizes: &[(f64, f64)],
    bin: f64,
    pad: f64,
    policy: &UvPolicy,
) -> Option<Vec<(f64, f64, bool)>> {
    let n = sizes.len();
    let mut ord_max: Vec<usize> = (0..n).collect();
    ord_max.sort_by(|&a, &b| {
        sizes[b]
            .0
            .max(sizes[b].1)
            .total_cmp(&sizes[a].0.max(sizes[a].1))
            .then_with(|| (sizes[b].0 * sizes[b].1).total_cmp(&(sizes[a].0 * sizes[a].1)))
    });
    let mut ord_area: Vec<usize> = (0..n).collect();
    ord_area.sort_by(|&a, &b| (sizes[b].0 * sizes[b].1).total_cmp(&(sizes[a].0 * sizes[a].1)));
    let mut ord_perim: Vec<usize> = (0..n).collect();
    ord_perim.sort_by(|&a, &b| (sizes[b].0 + sizes[b].1).total_cmp(&(sizes[a].0 + sizes[a].1)));

    let mut ord_diff: Vec<usize> = (0..n).collect();
    ord_diff.sort_by(|&a, &b| {
        (sizes[b].0 - sizes[b].1)
            .abs()
            .total_cmp(&(sizes[a].0 - sizes[a].1).abs())
            .then_with(|| (sizes[b].0 * sizes[b].1).total_cmp(&(sizes[a].0 * sizes[a].1)))
    });
    let mut ord_min: Vec<usize> = (0..n).collect();
    ord_min.sort_by(|&a, &b| {
        sizes[b]
            .0
            .min(sizes[b].1)
            .total_cmp(&sizes[a].0.min(sizes[a].1))
            .then_with(|| {
                sizes[b]
                    .0
                    .max(sizes[b].1)
                    .total_cmp(&sizes[a].0.max(sizes[a].1))
            })
    });
    let mut ord_ratio: Vec<usize> = (0..n).collect();
    ord_ratio.sort_by(|&a, &b| {
        let ra = sizes[a].0.max(sizes[a].1) / sizes[a].0.min(sizes[a].1).max(1e-6);
        let rb = sizes[b].0.max(sizes[b].1) / sizes[b].0.min(sizes[b].1).max(1e-6);
        rb.total_cmp(&ra)
            .then_with(|| (sizes[b].0 * sizes[b].1).total_cmp(&(sizes[a].0 * sizes[a].1)))
    });

    let all_ords = [
        &ord_max, &ord_area, &ord_perim, &ord_diff, &ord_min, &ord_ratio,
    ];
    let p_sort = (policy.primary_sort as usize).min(all_ords.len() - 1);
    let p_heur = match policy.primary_heur {
        0 => PackHeuristic::Bssf,
        1 => PackHeuristic::Blsf,
        2 => PackHeuristic::Baf,
        3 => PackHeuristic::Bl,
        _ => PackHeuristic::Cp,
    };
    if !matches!(p_heur, PackHeuristic::Cp) || n <= 36 {
        if let Some(p) = try_pack_single(sizes, all_ords[p_sort], p_heur, bin, pad) {
            return Some(p);
        }
    }

    // Fast heuristics first, then deeper ContactPoint & extra sort orders
    for (oi, &ord) in all_ords.iter().enumerate() {
        for (hi, heur) in [
            PackHeuristic::Bssf,
            PackHeuristic::Blsf,
            PackHeuristic::Baf,
            PackHeuristic::Bl,
        ]
        .into_iter()
        .enumerate()
        {
            if oi == p_sort && hi == (policy.primary_heur as usize) {
                continue;
            }
            if let Some(p) = try_pack_single(sizes, ord, heur, bin, pad) {
                return Some(p);
            }
        }
    }
    if n <= 36 {
        for &(oi, ord) in &[
            (1usize, &ord_area),
            (0usize, &ord_max),
            (2usize, &ord_perim),
        ] {
            if oi == p_sort && matches!(p_heur, PackHeuristic::Cp) {
                continue;
            }
            if let Some(p) = try_pack_single(sizes, ord, PackHeuristic::Cp, bin, pad) {
                return Some(p);
            }
        }
    }
    // Deterministic local 2-opt order swap search for compact chart sets (boosts 5-28 chart meshes!)
    let perm_trials: usize = policy.perm_trials;
    if (4..=28).contains(&n) && perm_trials > 0 {
        let mut ord = ord_area.clone();
        let mut seed: u64 = 0x9E37_79B9_7F4A_7C15 ^ (n as u64);
        for _ in 0..perm_trials {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            let i = ((seed >> 33) as usize) % n;
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            let j = ((seed >> 33) as usize) % n;
            if i == j {
                continue;
            }
            ord.swap(i, j);
            if let Some(p) = try_pack_single(sizes, &ord, PackHeuristic::Bssf, bin, pad) {
                return Some(p);
            }
            if let Some(p) = try_pack_single(sizes, &ord, PackHeuristic::Baf, bin, pad) {
                return Some(p);
            }
            ord.swap(i, j);
        }
    }
    None
}

/// Options for Blender-compatible UV island packing (`E13`).
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct UvPackOptions {
    /// Fractional padding margin between packed islands (clamped to `[0.0, 0.25]`).
    pub margin: f32,
    /// Discrete candidate rotation step in degrees (`90.0` default; `0.0` disables rotation; e.g. `15.0` tests fine orientations).
    pub rotation_step_deg: f64,
    /// Keep any island containing at least one pinned vertex fixed in place.
    pub lock_pinned: bool,
    /// Number of UDIM tiles (`1` = single `[0, 1]^2` tile; `N > 1` distributes across tiles `1001..`).
    pub udim_tiles: usize,
}

impl Default for UvPackOptions {
    fn default() -> Self {
        Self {
            margin: 0.001,
            rotation_step_deg: 90.0,
            lock_pinned: false,
            udim_tiles: 1,
        }
    }
}

fn try_pack_into_free(
    sizes: &[(f64, f64)],
    free_init: Vec<Rect>,
    pad: f64,
    allow_rot90: bool,
) -> Option<Vec<(f64, f64, bool)>> {
    let mut order: Vec<usize> = (0..sizes.len()).collect();
    order.sort_by(|&a, &b| {
        sizes[b]
            .0
            .max(sizes[b].1)
            .total_cmp(&sizes[a].0.max(sizes[a].1))
            .then_with(|| (sizes[b].0 * sizes[b].1).total_cmp(&(sizes[a].0 * sizes[a].1)))
    });
    let mut free = free_init;
    let mut placed = vec![(0.0, 0.0, false); sizes.len()];
    for &idx in &order {
        let rw = sizes[idx].0 + pad;
        let rh = sizes[idx].1 + pad;
        let mut best_p1 = f64::INFINITY;
        let mut best_p2 = f64::INFINITY;
        let mut best_pos: Option<(f64, f64, f64, f64, bool)> = None;
        let candidates: Vec<(f64, f64, bool)> = if allow_rot90 {
            vec![(rw, rh, false), (rh, rw, true)]
        } else {
            vec![(rw, rh, false)]
        };
        for fr in &free {
            for &(cand_w, cand_h, rot) in &candidates {
                if cand_w <= fr.w + 1e-9 && cand_h <= fr.h + 1e-9 {
                    let p1 = (fr.w - cand_w).min(fr.h - cand_h);
                    let p2 = (fr.w - cand_w).max(fr.h - cand_h);
                    if p1 < best_p1 - 1e-9 || ((p1 - best_p1).abs() <= 1e-9 && p2 < best_p2) {
                        best_p1 = p1;
                        best_p2 = p2;
                        best_pos = Some((fr.x, fr.y, cand_w, cand_h, rot));
                    }
                }
            }
        }
        let (px, py, pw, ph, rot) = best_pos?;
        placed[idx] = (px + pad * 0.5, py + pad * 0.5, rot);
        let mut next_free = Vec::with_capacity(free.len() + 4);
        for fr in &free {
            if px >= fr.x + fr.w - 1e-9
                || px + pw <= fr.x + 1e-9
                || py >= fr.y + fr.h - 1e-9
                || py + ph <= fr.y + 1e-9
            {
                next_free.push(*fr);
                continue;
            }
            if px > fr.x + 1e-9 {
                next_free.push(Rect { x: fr.x, y: fr.y, w: px - fr.x, h: fr.h });
            }
            if px + pw < fr.x + fr.w - 1e-9 {
                next_free.push(Rect {
                    x: px + pw,
                    y: fr.y,
                    w: (fr.x + fr.w) - (px + pw),
                    h: fr.h,
                });
            }
            if py > fr.y + 1e-9 {
                next_free.push(Rect { x: fr.x, y: fr.y, w: fr.w, h: py - fr.y });
            }
            if py + ph < fr.y + fr.h - 1e-9 {
                next_free.push(Rect {
                    x: fr.x,
                    y: py + ph,
                    w: fr.w,
                    h: (fr.y + fr.h) - (py + ph),
                });
            }
        }
        free = next_free
            .into_iter()
            .filter(|r| r.w > 1e-6 && r.h > 1e-6)
            .collect();
    }
    Some(placed)
}

fn subtract_locked_rect(free: Vec<Rect>, lx: f64, ly: f64, lw: f64, lh: f64) -> Vec<Rect> {
    let mut next_free = Vec::with_capacity(free.len() + 4);
    for fr in &free {
        if lx >= fr.x + fr.w - 1e-9
            || lx + lw <= fr.x + 1e-9
            || ly >= fr.y + fr.h - 1e-9
            || ly + lh <= fr.y + 1e-9
        {
            next_free.push(*fr);
            continue;
        }
        if lx > fr.x + 1e-9 {
            next_free.push(Rect { x: fr.x, y: fr.y, w: lx - fr.x, h: fr.h });
        }
        if lx + lw < fr.x + fr.w - 1e-9 {
            next_free.push(Rect {
                x: lx + lw,
                y: fr.y,
                w: (fr.x + fr.w) - (lx + lw),
                h: fr.h,
            });
        }
        if ly > fr.y + 1e-9 {
            next_free.push(Rect { x: fr.x, y: fr.y, w: fr.w, h: ly - fr.y });
        }
        if ly + lh < fr.y + fr.h - 1e-9 {
            next_free.push(Rect {
                x: fr.x,
                y: ly + lh,
                w: fr.w,
                h: (fr.y + fr.h) - (ly + lh),
            });
        }
    }
    next_free
        .into_iter()
        .filter(|r| r.w > 1e-6 && r.h > 1e-6)
        .collect()
}

/// Pack UV islands of `mesh` into `[0, 1]^2` (or UDIM tiles when `udim_tiles > 1`)
/// with discrete rotation search, pinned-island locking, and unified `[0.0, 0.25]` margin (`E13`).
pub fn pack_uvs_with_options(
    mesh: &mut crate::mesh::PolyMesh,
    opts: &UvPackOptions,
    pinned_verts: Option<&std::collections::BTreeSet<usize>>,
) -> Result<super::types::UvStats, String> {
    if !opts.margin.is_finite() || opts.margin < 0.0 {
        return Err(format!("[CHECK] pack_uvs_with_options margin {} invalid", opts.margin));
    }
    if !opts.rotation_step_deg.is_finite() || opts.rotation_step_deg < 0.0 {
        return Err(format!(
            "[CHECK] pack_uvs_with_options rotation_step_deg {} invalid",
            opts.rotation_step_deg
        ));
    }
    if opts.udim_tiles == 0 {
        return Err("[CHECK] pack_uvs_with_options udim_tiles must be >= 1".into());
    }
    let islands = super::edit::uv_islands(mesh)
        .into_iter()
        .filter(|i| !i.is_empty())
        .collect::<Vec<_>>();
    if islands.is_empty() {
        return Ok(super::charts::recompute_uv_stats(mesh, 0));
    }
    let n = islands.len();
    let margin = super::types::UnwrapOptions::clamp_margin(opts.margin);
    let allow_rot90 = opts.rotation_step_deg > 0.0;

    // Optional fine pre-rotation sweep for unlocked islands when 0 < rotation_step_deg < 89.9.
    let mut is_locked = vec![false; n];
    if opts.lock_pinned {
        if let Some(pins) = pinned_verts {
            for (ii, island) in islands.iter().enumerate() {
                if island
                    .iter()
                    .any(|&fi| mesh.faces[fi].verts.iter().any(|v| pins.contains(v)))
                {
                    is_locked[ii] = true;
                }
            }
        }
    }

    if opts.rotation_step_deg > 0.0 && opts.rotation_step_deg < 89.9 {
        let step_rad = opts.rotation_step_deg.to_radians();
        let n_steps = ((std::f64::consts::PI / step_rad).ceil() as usize).clamp(1, 72);
        for (ii, island) in islands.iter().enumerate() {
            if is_locked[ii] {
                continue;
            }
            let mut best_area = f64::INFINITY;
            let mut best_angle = 0.0f64;
            for k in 0..n_steps {
                let ang = k as f64 * step_rad;
                let (s, c) = ang.sin_cos();
                let (mut mnu, mut mxu, mut mnv, mut mxv) =
                    (f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY);
                for &fi in island {
                    for &[u, v] in &mesh.faces[fi].uvs {
                        let ru = u as f64 * c - v as f64 * s;
                        let rv = u as f64 * s + v as f64 * c;
                        mnu = mnu.min(ru);
                        mxu = mxu.max(ru);
                        mnv = mnv.min(rv);
                        mxv = mxv.max(rv);
                    }
                }
                let area = (mxu - mnu) * (mxv - mnv);
                if area < best_area {
                    best_area = area;
                    best_angle = ang;
                }
            }
            if best_angle.abs() > 1e-9 {
                let (s, c) = best_angle.sin_cos();
                for &fi in island {
                    for uv in &mut mesh.faces[fi].uvs {
                        let (u, v) = (uv[0] as f64, uv[1] as f64);
                        uv[0] = (u * c - v * s) as f32;
                        uv[1] = (u * s + v * c) as f32;
                    }
                }
            }
        }
    }

    // Measure current island bboxes.
    let mut boxes: Vec<([f64; 2], [f64; 2])> = Vec::with_capacity(n);
    for island in &islands {
        let (mut mn, mut mx) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
        for &fi in island {
            for &uv in &mesh.faces[fi].uvs {
                mn[0] = mn[0].min(uv[0] as f64);
                mn[1] = mn[1].min(uv[1] as f64);
                mx[0] = mx[0].max(uv[0] as f64);
                mx[1] = mx[1].max(uv[1] as f64);
            }
        }
        if !mn[0].is_finite() {
            mn = [0.0, 0.0];
            mx = [0.0, 0.0];
        }
        boxes.push((mn, mx));
    }

    let unlocked_indices: Vec<usize> = (0..n).filter(|&i| !is_locked[i]).collect();
    if unlocked_indices.is_empty() {
        return Ok(super::charts::recompute_uv_stats(mesh, n));
    }

    if opts.udim_tiles > 1 && is_locked.iter().all(|&l| !l) {
        let k_tiles = opts.udim_tiles.min(unlocked_indices.len());
        let mut sorted = unlocked_indices;
        sorted.sort_by(|&a, &b| {
            let aa = (boxes[a].1[0] - boxes[a].0[0]) * (boxes[a].1[1] - boxes[a].0[1]);
            let ab = (boxes[b].1[0] - boxes[b].0[0]) * (boxes[b].1[1] - boxes[b].0[1]);
            ab.total_cmp(&aa)
        });
        let mut buckets: Vec<Vec<usize>> = vec![Vec::new(); k_tiles];
        let mut bucket_area = vec![0.0f64; k_tiles];
        for ii in sorted {
            let t = bucket_area
                .iter()
                .enumerate()
                .min_by(|a, b| a.1.total_cmp(b.1))
                .map(|(idx, _)| idx)
                .unwrap_or(0);
            let a = (boxes[ii].1[0] - boxes[ii].0[0]).max(1e-6)
                * (boxes[ii].1[1] - boxes[ii].0[1]).max(1e-6);
            buckets[t].push(ii);
            bucket_area[t] += a;
        }
        // Pack each tile independently to find its minimum square bin, then normalize all
        // tiles by the global max_bin so texel density remains uniform across UDIM tiles.
        let policy = UvPolicy::baseline();
        let mut tile_plans: Vec<(Vec<usize>, Vec<(f64, f64, bool)>, f64)> = Vec::with_capacity(k_tiles);
        let mut global_bin = 1e-6f64;
        for bkt in buckets {
            let b_sizes: Vec<(f64, f64)> = bkt
                .iter()
                .map(|&ii| {
                    (
                        (boxes[ii].1[0] - boxes[ii].0[0]).max(1e-6),
                        (boxes[ii].1[1] - boxes[ii].0[1]).max(1e-6),
                    )
                })
                .collect();
            let total: f64 = b_sizes.iter().map(|(w, h)| w * h).sum();
            let max_dim = b_sizes.iter().map(|(w, h)| w.max(*h)).fold(1e-6f64, f64::max);
            let pad = margin * total.sqrt().max(max_dim);
            let mut lo = total.sqrt().max(max_dim + pad);
            let mut hi = (lo * 2.0 + pad * b_sizes.len() as f64).max(max_dim + pad);
            let pack_fn = |sz: &[(f64, f64)], bin: f64| -> Option<Vec<(f64, f64, bool)>> {
                if allow_rot90 {
                    try_pack_maxrects(sz, bin, pad, &policy)
                } else {
                    try_pack_into_free(sz, vec![Rect { x: 0.0, y: 0.0, w: bin, h: bin }], pad, false)
                }
            };
            let mut guard = 0usize;
            while pack_fn(&b_sizes, hi).is_none() && guard < 32 {
                hi *= 1.5;
                guard += 1;
            }
            let mut best_bin = hi;
            let mut best_pack = pack_fn(&b_sizes, hi).unwrap_or_else(|| vec![(0.0, 0.0, false); bkt.len()]);
            for _ in 0..12 {
                let mid = 0.5 * (lo + hi);
                if let Some(p) = pack_fn(&b_sizes, mid) {
                    best_bin = mid;
                    best_pack = p;
                    hi = mid;
                } else {
                    lo = mid;
                }
            }
            global_bin = global_bin.max(best_bin);
            tile_plans.push((bkt, best_pack, best_bin));
        }
        let inv_bin = 1.0 / global_bin.max(1e-9);
        for (tile_idx, (bkt, pack, _)) in tile_plans.into_iter().enumerate() {
            let tile_u = (tile_idx % 10) as f64;
            let tile_v = (tile_idx / 10) as f64;
            for (loc, &ii) in bkt.iter().enumerate() {
                let (mn, mx) = boxes[ii];
                let isl_w = mx[0] - mn[0];
                let (px, py, rot) = pack[loc];
                for &fi in &islands[ii] {
                    for uv in &mut mesh.faces[fi].uvs {
                        let lx = uv[0] as f64 - mn[0];
                        let ly = uv[1] as f64 - mn[1];
                        let (rx, ry) = if rot { (ly, isl_w - lx) } else { (lx, ly) };
                        uv[0] = (tile_u + ((px + rx) * inv_bin).clamp(0.0, 1.0)) as f32;
                        uv[1] = (tile_v + ((py + ry) * inv_bin).clamp(0.0, 1.0)) as f32;
                    }
                }
            }
        }
        return Ok(super::charts::recompute_uv_stats(mesh, n));
    }

    // Standard single-tile pack (optionally respecting locked pinned islands in [0, 1]^2).
    if is_locked.iter().any(|&l| l) {
        let mut free_unit = vec![Rect { x: 0.0, y: 0.0, w: 1.0, h: 1.0 }];
        for (ii, &(mn, mx)) in boxes.iter().enumerate() {
            if is_locked[ii] {
                let lx = (mn[0] - margin * 0.5).max(0.0);
                let ly = (mn[1] - margin * 0.5).max(0.0);
                let lw = (mx[0] - mn[0] + margin).max(1e-6);
                let lh = (mx[1] - mn[1] + margin).max(1e-6);
                free_unit = subtract_locked_rect(free_unit, lx, ly, lw, lh);
            }
        }
        let u_sizes: Vec<(f64, f64)> = unlocked_indices
            .iter()
            .map(|&ii| {
                (
                    (boxes[ii].1[0] - boxes[ii].0[0]).max(1e-6),
                    (boxes[ii].1[1] - boxes[ii].0[1]).max(1e-6),
                )
            })
            .collect();
        // Find largest scale factor `s <= inv_max` fitting unlocked islands cleanly into `free_unit`.
        let mut free_area: f64 = free_unit.iter().map(|r| r.w * r.h).sum();
        if free_area <= 1e-6 {
            free_area = 0.25;
        }
        let u_area: f64 = u_sizes.iter().map(|(w, h)| w * h).sum::<f64>().max(1e-9);
        let mut hi_s = (free_area / u_area).sqrt().min(100.0);
        let mut lo_s = 0.0f64;
        let mut best_pack: Option<(f64, Vec<(f64, f64, bool)>)> = None;
        for _ in 0..16 {
            let mid_s = if best_pack.is_none() {
                hi_s
            } else {
                0.5 * (lo_s + hi_s)
            };
            let scaled: Vec<(f64, f64)> = u_sizes
                .iter()
                .map(|&(w, h)| (w * mid_s, h * mid_s))
                .collect();
            if let Some(p) = try_pack_into_free(&scaled, free_unit.clone(), margin, allow_rot90) {
                best_pack = Some((mid_s, p));
                lo_s = mid_s;
            } else {
                hi_s = if best_pack.is_none() { mid_s * 0.5 } else { mid_s };
            }
        }
        if let Some((scale, pack)) = best_pack {
            for (loc, &ii) in unlocked_indices.iter().enumerate() {
                let (mn, mx) = boxes[ii];
                let isl_w = mx[0] - mn[0];
                let (px, py, rot) = pack[loc];
                for &fi in &islands[ii] {
                    for uv in &mut mesh.faces[fi].uvs {
                        let lx = (uv[0] as f64 - mn[0]) * scale;
                        let ly = (uv[1] as f64 - mn[1]) * scale;
                        let (rx, ry) = if rot { (ly, isl_w * scale - lx) } else { (lx, ly) };
                        uv[0] = (px + rx).clamp(0.0, 1.0) as f32;
                        uv[1] = (py + ry).clamp(0.0, 1.0) as f32;
                    }
                }
            }
            return Ok(super::charts::recompute_uv_stats(mesh, n));
        }
    }

    let sizes: Vec<(f64, f64)> = boxes
        .iter()
        .map(|(mn, mx)| ((mx[0] - mn[0]).max(1e-6), (mx[1] - mn[1]).max(1e-6)))
        .collect();
    let total: f64 = sizes.iter().map(|(w, h)| w * h).sum();
    let max_dim = sizes.iter().map(|(w, h)| w.max(*h)).fold(1e-6f64, f64::max);
    let pad = margin * total.sqrt().max(max_dim);
    let mut lo = total.sqrt().max(max_dim + pad);
    let mut hi = (lo * 2.0 + pad * n as f64).max(max_dim + pad);
    let policy = UvPolicy::baseline();
    let pack_fn = |bin: f64| -> Option<Vec<(f64, f64, bool)>> {
        if allow_rot90 {
            try_pack_maxrects(&sizes, bin, pad, &policy)
        } else {
            try_pack_into_free(&sizes, vec![Rect { x: 0.0, y: 0.0, w: bin, h: bin }], pad, false)
        }
    };
    let mut guard = 0usize;
    while pack_fn(hi).is_none() && guard < 32 {
        hi *= 1.5;
        guard += 1;
    }
    let mut best_bin = hi;
    let mut best_pack = pack_fn(hi).unwrap_or_else(|| vec![(0.0, 0.0, false); n]);
    for _ in 0..14 {
        let mid = 0.5 * (lo + hi);
        if let Some(p) = pack_fn(mid) {
            best_bin = mid;
            best_pack = p;
            hi = mid;
        } else {
            lo = mid;
        }
    }
    let inv_bin = 1.0 / best_bin.max(1e-9);
    for (ii, island) in islands.iter().enumerate() {
        let (mn, mx) = boxes[ii];
        let isl_w = mx[0] - mn[0];
        let (px, py, rot) = best_pack[ii];
        for &fi in island {
            for uv in &mut mesh.faces[fi].uvs {
                let lx = uv[0] as f64 - mn[0];
                let ly = uv[1] as f64 - mn[1];
                let (rx, ry) = if rot { (ly, isl_w - lx) } else { (lx, ly) };
                uv[0] = ((px + rx) * inv_bin).clamp(0.0, 1.0) as f32;
                uv[1] = ((py + ry) * inv_bin).clamp(0.0, 1.0) as f32;
            }
        }
    }
    Ok(super::charts::recompute_uv_stats(mesh, n))
}
