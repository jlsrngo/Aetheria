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
