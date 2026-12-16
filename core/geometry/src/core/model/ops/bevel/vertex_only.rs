//! Vertex-only bevel (kernel parity K16): Blender `build_boundary_vertex_only`
//! (`bmesh_bevel.cc` at pin `065ab41f…`) — one boundary vertex per incident edge
//! at `slide_dist(edge, v, offset)`, boundary profiles between consecutive
//! boundary verts with the original vertex as profile middle
//! (`set_profile_params`, affect-vertices case), filled as `M_POLY` for
//! `segments == 1` and as the `M_ADJ` vertex mesh for `segments > 1` with the
//! center placed by `find_profile_fullness`. Two-edge vertices take the
//! `M_NONE` path (`bevel_vert_two_edges`): profile points are inserted into the
//! incident faces and no patch face is emitted. Offset clamping follows
//! `vertex_collide_offset` (both selected ends meet at the edge midpoint).
//!
//! Documented deviations from the pin:
//! - For power-of-two segment counts (2/4/8) the `M_ADJ` patch is now a
//!   Levin sector grid with an abstract `cubic_subdiv` port (boundary
//!   smoothing, face/edge/interior Catmull-Clark rules, Sabin center for
//!   each level and the final even center), emitted with boundary slots
//!   resolved to the existing profile verts and `center_idx` updated to the
//!   Sabin-gamma center position (`grid.get(0, ns2, ns2)`). Non-pow2 segment
//!   counts (3/5/6/7) go through a ported `interp_vmesh` bilinear resample
//!   from the next pow2 grid (canonical-slot counts match Blender; even non-pow2
//!   counts preserve the resampled Sabin center).
//! - `find_profile_fullness` is clamped to `[0, 1]`; Blender's square-profile
//!   cases bypass `adj_vmesh` via special paths, while the bare regression
//!   extrapolates the center past the original vertex.
//! - `vmesh_method == Cutoff` is ignored by Blender for vertex-only bevels at
//!   this pin (`build_boundary_vertex_only` always selects `M_POLY`/`M_ADJ`;
//!   cutoff only applies to edge-bevel corners in `build_boundary`), so this
//!   API exposes no cutoff method. The parity doc's "Fan/Intersect" naming
//!   does not match the pin's `ADJ`/`CUTOFF` enum.
//! - Vertices whose incident faces do not form a single fan cycle are left
//!   unbeveled (same fallback as the general edge path).

use super::super::*;
use super::general::bevel_profile_samples;

/// Center fraction from the boundvert centroid toward the original vertex
/// (Blender `find_profile_fullness`, non-custom profiles).
pub(super) fn vertex_bevel_fullness(segments: usize, super_r: f64) -> f64 {
    // Precalculated fullness for the circle profile (r == 2), nsegs 1..=11.
    const CIRCLE_FULLNESS: [f64; 11] = [
        0.0, 0.559, 0.642, 0.551, 0.646, 0.624, 0.646, 0.619, 0.647, 0.639, 0.647,
    ];
    let fullness = if (super_r - 1.0).abs() < 1e-4 {
        0.0 // PRO_LINE_R
    } else if (super_r - 2.0).abs() < 1e-4 && (1..=11).contains(&segments) {
        CIRCLE_FULLNESS[segments - 1]
    } else {
        // `bp.pro_super_r = -log(2) / log(sqrt(profile))` inverted; linear
        // regression fit (separate for even/odd segment counts).
        let profile = 2f64.powf(-2.0 / super_r);
        if segments % 2 == 0 {
            2.4506 * profile - 0.000003 * segments as f64 - 0.6266
        } else {
            2.3635 * profile + 0.000152 * segments as f64 - 0.6060
        }
    };
    fullness.clamp(0.0, 1.0)
}

/// Abstract Levin sector grid for vertex-bevel patches (Blender
/// `cubic_subdiv`, `bmesh_bevel.cc`): full-slot position grid over
/// (sector i, ring j, profile k) with canonical-slot equivalence
/// across sector seams (`mesh_vert_canon`/`is_canon` indexing from
/// the pin); odd segment counts arise only via `interp_vmesh`.
struct SectorGrid {
    n: usize,
    seg: usize,
    pos: Vec<Vec3>,
}

impl SectorGrid {
    fn new(n: usize, seg: usize) -> Self {
        Self { n, seg, pos: vec![Vec3::ZERO; n * (seg / 2 + 1) * (seg + 1)] }
    }
    fn idx(&self, i: usize, j: usize, k: usize) -> usize {
        (i % self.n) * (self.seg + 1) * (self.seg / 2 + 1) + j * (self.seg + 1) + k
    }
    fn get(&self, i: usize, j: usize, k: usize) -> Vec3 {
        self.pos[self.idx(i, j, k)]
    }
    fn set(&mut self, i: usize, j: usize, k: usize, p: Vec3) {
        let id = self.idx(i, j, k);
        self.pos[id] = p;
    }
    fn canon(&self, i: usize, j: usize, k: usize) -> (usize, usize, usize) {
        // Blender `mesh_vert_canon` verbatim: for odd seg the whole
        // j<=ns2,k<=ns2 block (incl. the per-sector center ring
        // (i,ns2,ns2)) is canonical; for even seg only j<ns2,k<=ns2
        // plus the single shared center (0,ns2,ns2) is.
        let n = self.n;
        let ns = self.seg;
        let ns2 = ns / 2;
        let odd = ns % 2 == 1;
        let i = i % n;
        if !odd && j == ns2 && k == ns2 {
            (0, j, k)
        } else if (j < ns2 || (odd && j == ns2)) && k <= ns2 {
            (i, j, k)
        } else if k <= ns2 {
            ((i + n - 1) % n, k, ns - j)
        } else {
            ((i + 1) % n, ns - k, j)
        }
    }
    fn get_canon(&self, i: usize, j: usize, k: usize) -> Vec3 {
        let (a, b, c) = self.canon(i, j, k);
        self.get(a, b, c)
    }
    fn set_canon(&mut self, i: usize, j: usize, k: usize, p: Vec3) {
        let (a, b, c) = self.canon(i, j, k);
        self.set(a, b, c, p);
    }
    fn copy_equiv(&mut self) {
        let ns = self.seg;
        let ns2 = ns / 2;
        let mut updates: Vec<(usize, Vec3)> = Vec::new();
        for i in 0..self.n {
            for j in 0..=ns2 {
                for k in 0..=ns {
                    let (a, b, c) = self.canon(i, j, k);
                    if (a, b, c) != (i, j, k) {
                        updates.push((self.idx(i, j, k), self.pos[self.idx(a, b, c)]));
                    }
                }
            }
        }
        for (id, p) in updates {
            self.pos[id] = p;
        }
    }
}

fn sg_avg4(a: Vec3, b: Vec3, c: Vec3, d: Vec3) -> Vec3 {
    (a + b + c + d) * 0.25
}

/// Sabin gamma for the center rule (Levin 1999; Blender `sabin_gamma`).
fn sabin_gamma(n: usize) -> f64 {
    match n {
        0 | 1 | 2 => 0.0,
        3 => 0.065247584,
        4 => 0.25,
        5 => 0.401983447,
        6 => 0.523423277,
        _ => {
            let k = (std::f64::consts::PI / n as f64).cos();
            let k2 = k * k;
            let k4 = k2 * k2;
            let k6 = k4 * k2;
            let y = (3.0f64.sqrt() * (64.0 * k6 - 144.0 * k4 + 135.0 * k2 - 27.0).max(0.0).sqrt() + 9.0 * k).powf(1.0 / 3.0);
            let x = 0.480749856769136 * y - 0.231120424783545 * (12.0 * k2 - 9.0) / y;
            (k * x + 2.0 * k2 - 1.0) / (x * x * (k * x + 1.0))
        }
    }
}

fn sector_profile_point(samples: &[(f64, f64)], va: Vec3, vb: Vec3, orig: Vec3, k: usize) -> Vec3 {
    let (s, c) = samples[k];
    va * (1.0 - c) + vb * (1.0 - s) + orig * (c + s - 1.0)
}

/// One abstract Levin cubic-subdivision step (seg -> 2*seg), ported from
/// Blender `cubic_subdiv` (`bmesh_bevel.cc`): boundary smoothing with
/// copy-back, face/edge/interior Catmull-Clark rules, Sabin center, and
/// the final exact-profile boundary overwrite.
fn cubic_subdiv(grid: &mut SectorGrid, bound_pos: &[Vec3], orig_p: Vec3, super_r: f64) -> SectorGrid {
    let n = grid.n;
    let ns = grid.seg;
    let ns2 = ns / 2;
    let ns_out = 2 * ns;
    let samples_out = bevel_profile_samples(ns_out, super_r);
    let mut outg = SectorGrid::new(n, ns_out);
    // 1. Even boundary smoothing (copied endpoints unchanged).
    for i in 0..n {
        outg.set(i, 0, 0, grid.get(i, 0, 0));
        for k in 1..ns {
            let co = grid.get(i, 0, k);
            let acc = grid.get(i, 0, k - 1) + grid.get(i, 0, k + 1) - co * 2.0;
            outg.set(i, 0, 2 * k, co - acc * (1.0 / 6.0));
        }
    }
    // 2. Odd boundary verts from exact profile points, smoothed.
    for i in 0..n {
        let (va, vb) = (bound_pos[i], bound_pos[(i + 1) % n]);
        let mut k = 1usize;
        while k < ns_out {
            let mut co = sector_profile_point(&samples_out, va, vb, orig_p, k);
            let acc = outg.get_canon(i, 0, k - 1) + outg.get_canon(i, 0, k + 1) - co * 2.0;
            co = co - acc * (1.0 / 6.0);
            outg.set_canon(i, 0, k, co);
            k += 2;
        }
    }
    outg.copy_equiv();
    // 3. Copy smoothed evens back into the input grid (feeds interior).
    for i in 0..n {
        for k in 0..ns {
            let p = outg.get_canon(i, 0, 2 * k);
            grid.set(i, 0, k, p);
        }
    }
    grid.copy_equiv();
    // 4. Face verts.
    for i in 0..n {
        for j in 0..ns2 {
            for k in 0..ns2 {
                let p = sg_avg4(grid.get(i, j, k), grid.get(i, j, k + 1), grid.get(i, j + 1, k), grid.get(i, j + 1, k + 1));
                outg.set(i, 2 * j + 1, 2 * k + 1, p);
            }
        }
    }
    // 5. Vertical edge verts.
    for i in 0..n {
        for j in 0..ns2 {
            for k in 1..=ns2 {
                let p = sg_avg4(grid.get(i, j, k), grid.get(i, j + 1, k), outg.get_canon(i, 2 * j + 1, 2 * k - 1), outg.get_canon(i, 2 * j + 1, 2 * k + 1));
                outg.set(i, 2 * j + 1, 2 * k, p);
            }
        }
    }
    // 6. Horizontal edge verts.
    for i in 0..n {
        for j in 1..ns2 {
            for k in 0..ns2 {
                let p = sg_avg4(grid.get(i, j, k), grid.get(i, j, k + 1), outg.get_canon(i, 2 * j - 1, 2 * k + 1), outg.get_canon(i, 2 * j + 1, 2 * k + 1));
                outg.set(i, 2 * j, 2 * k + 1, p);
            }
        }
    }
    // 7. Interior verts (alpha + beta*face-avg + gamma*orig, beta=-gamma).
    for i in 0..n {
        for j in 1..ns2 {
            for k in 1..=ns2 {
                let co1 = sg_avg4(outg.get_canon(i, 2 * j, 2 * k - 1), outg.get_canon(i, 2 * j, 2 * k + 1), outg.get_canon(i, 2 * j - 1, 2 * k), outg.get_canon(i, 2 * j + 1, 2 * k));
                let co2 = sg_avg4(outg.get_canon(i, 2 * j - 1, 2 * k - 1), outg.get_canon(i, 2 * j + 1, 2 * k - 1), outg.get_canon(i, 2 * j - 1, 2 * k + 1), outg.get_canon(i, 2 * j + 1, 2 * k + 1));
                let p = co1 - co2 * 0.25 + grid.get(i, j, k) * 0.25;
                outg.set(i, 2 * j, 2 * k, p);
            }
        }
    }
    outg.copy_equiv();
    // 8. Center vert (Sabin gamma).
    let gamma = sabin_gamma(n);
    let mut co1 = Vec3::ZERO;
    let mut co2 = Vec3::ZERO;
    for i in 0..n {
        co1 += outg.get(i, ns, ns - 1);
        co2 += outg.get(i, ns - 1, ns - 1);
        co2 += outg.get(i, ns - 1, ns + 1);
    }
    let center_co = co1 * (1.0 / n as f64) - co2 * (gamma / (2.0 * n as f64)) + grid.get(0, ns2, ns2) * gamma;
    for i in 0..n {
        outg.set(i, ns, ns, center_co);
    }
    // 9. Final boundary overwrite with exact profile points.
    for i in 0..n {
        let (va, vb) = (bound_pos[i], bound_pos[(i + 1) % n]);
        for k in 0..=ns_out {
            let p = sector_profile_point(&samples_out, va, vb, orig_p, k);
            outg.set(i, 0, k, p);
            if k >= ns && k < ns_out {
                outg.set((i + 1) % n, ns_out - k, 0, p);
            }
        }
    }
    outg.copy_equiv();
    outg
}

/// Resamples a pow2 sector grid to a non-pow2 target segment count by
/// bilinear interpolation over boundary-arc fractions (Blender
/// `interp_vmesh`, `bmesh_bevel.cc`): output boundary row lands on
/// input boundary chords at target profile arc-fractions (emission
/// pins boundary indices afterwards, so positions there are unused).
fn interp_vmesh(
    grid: &SectorGrid,
    target: usize,
    bound_pos: &[Vec3],
    orig_p: Vec3,
    super_r: f64,
) -> SectorGrid {
    let n = grid.n;
    let ns_in = grid.seg;
    let ns2t = target / 2;
    let odd = target % 2 == 1;
    let fracs: Vec<Vec<f64>> = (0..n)
        .map(|i| {
            let mut cum = vec![0.0f64];
            let mut sum = 0.0;
            let mut prev = grid.get(i, 0, 0);
            for k in 1..=ns_in {
                let cur = grid.get(i, 0, k);
                sum += (cur - prev).len();
                cum.push(sum);
                prev = cur;
            }
            if sum > 0.0 {
                for v in &mut cum[1..] {
                    *v /= sum;
                }
            }
            cum
        })
        .collect();
    let samples_t = bevel_profile_samples(target, super_r);
    let new_fracs: Vec<Vec<f64>> = (0..n)
        .map(|i| {
            let (va, vb) = (bound_pos[i], bound_pos[(i + 1) % n]);
            let mut cum = vec![0.0f64];
            let mut sum = 0.0;
            let mut prev = sector_profile_point(&samples_t, va, vb, orig_p, 0);
            for k in 1..=target {
                let cur = sector_profile_point(&samples_t, va, vb, orig_p, k);
                sum += (cur - prev).len();
                cum.push(sum);
                prev = cur;
            }
            if sum > 0.0 {
                for v in &mut cum[1..] {
                    *v /= sum;
                }
            }
            cum
        })
        .collect();
    let interp_range = |fracs: &[f64], ns: usize, target: f64| -> (usize, f64) {
        let mut k = 0usize;
        while k < ns && fracs[k + 1] < target {
            k += 1;
        }
        let denom = fracs[k + 1] - fracs[k];
        let rest = if denom > 1e-18 {
            ((target - fracs[k]) / denom).clamp(0.0, 1.0)
        } else {
            0.0
        };
        (k, rest)
    };
    let mut outg = SectorGrid::new(n, target);
    for i in 0..n {
        let prev_i = (i + n - 1) % n;
        for j in 0..(ns2t + odd as usize) {
            for k in 0..=ns2t {
                let (k_in, restk) = interp_range(&fracs[i], ns_in, new_fracs[i][k]);
                let (kprev, restp) = interp_range(&fracs[prev_i], ns_in, new_fracs[prev_i][target - j]);
                let mut j_in = ns_in - kprev;
                let mut restj = -restp;
                if restj > -1e-6 {
                    restj = 0.0;
                } else {
                    j_in = j_in.saturating_sub(1);
                    restj = 1.0 + restj;
                }
                let co = if restj.abs() < 1e-6 && restk.abs() < 1e-6 {
                    grid.get_canon(i, j_in, k_in)
                } else {
                    let j0inc = if restj.abs() < 1e-6 || j_in == ns_in { 0 } else { 1 };
                    let k0inc = if restk.abs() < 1e-6 || k_in == ns_in { 0 } else { 1 };
                    let q0 = grid.get_canon(i, j_in, k_in);
                    let q1 = grid.get_canon(i, j_in, k_in + k0inc);
                    let q2 = grid.get_canon(i, j_in + j0inc, k_in + k0inc);
                    let q3 = grid.get_canon(i, j_in + j0inc, k_in);
                    q0 * (1.0 - restk) * (1.0 - restj)
                        + q1 * restk * (1.0 - restj)
                        + q2 * restk * restj
                        + q3 * (1.0 - restk) * restj
                };
                outg.set(i, j, k, co);
            }
        }
    }
    if !odd {
        outg.set(0, ns2t, ns2t, grid.get(0, ns_in / 2, ns_in / 2));
    }
    outg.copy_equiv();
    outg
}

/// Builds sector-grid patch faces for one beveled vertex: abstract
/// Levin grid subdivided to a pow2 segment count and resampled by
/// `interp_vmesh` when `segments` is not a power of two, emitted with
/// boundary slots resolved to the existing `sector_chains` verts and
/// the center pinned to the existing fullness center vert.
#[allow(clippy::too_many_arguments)]
pub(super) fn build_sector_patch(
    out: &mut PolyMesh,
    bound_pos: &[Vec3],
    sector_chains: &[SmallVec<[usize; 8]>],
    orig_p: Vec3,
    center_pos: Vec3,
    center_idx: usize,
    segments: usize,
    super_r: f64,
) -> Vec<SmallVec<[usize; 4]>> {
    let n = bound_pos.len();
    let samples2 = bevel_profile_samples(2, super_r);
    let mut grid = SectorGrid::new(n, 2);
    for i in 0..n {
        grid.set(i, 0, 0, bound_pos[i]);
        grid.set(i, 0, 1, sector_profile_point(&samples2, bound_pos[i], bound_pos[(i + 1) % n], orig_p, 1));
    }
    grid.set(0, 1, 1, center_pos);
    grid.copy_equiv();
    while grid.seg < segments {
        grid = cubic_subdiv(&mut grid, bound_pos, orig_p, super_r);
    }
    if grid.seg != segments {
        grid = interp_vmesh(&grid, segments, bound_pos, orig_p, super_r);
    }
    emit_sector_grid_faces(out, &grid, sector_chains, center_idx)
}

/// Edge-bevel corner patch (`M_ADJ`) using the actual resolved lateral
/// boundary curves `sector_chains` (from incident edge bevel strips) instead
/// of re-projecting boundaries toward `orig_p` as vertex-only bevel does.
#[allow(clippy::too_many_arguments)]
pub(super) fn build_sector_patch_chains(
    out: &mut PolyMesh,
    bound_pos: &[Vec3],
    sector_chains: &[SmallVec<[usize; 8]>],
    segments: usize,
    super_r: f64,
) -> Vec<SmallVec<[usize; 4]>> {
    let n = bound_pos.len();
    let chain_pts: Vec<Vec<Vec3>> = (0..n)
        .map(|i| {
            let ch = &sector_chains[(i + 1) % n];
            ch.iter().map(|&vi| out.verts[vi]).collect()
        })
        .collect();
    let sample_chain = |i: usize, t: f64| -> Vec3 {
        let pts = &chain_pts[i];
        if pts.is_empty() {
            return bound_pos[i];
        }
        if pts.len() == 1 {
            return pts[0];
        }
        let u = t.clamp(0.0, 1.0) * (pts.len() - 1) as f64;
        let idx = (u.floor() as usize).min(pts.len() - 2);
        let f = u - idx as f64;
        pts[idx] + (pts[idx + 1] - pts[idx]) * f
    };
    let bound_center = bound_pos.iter().fold(Vec3::ZERO, |a, &p| a + p) * (1.0 / n as f64);
    let bulge_avg = (0..n).fold(Vec3::ZERO, |acc, i| {
        let chord_mid = (bound_pos[i] + bound_pos[(i + 1) % n]) * 0.5;
        let arc_mid = sample_chain(i, 0.5);
        acc + (arc_mid - chord_mid)
    }) * (1.0 / n as f64);
    // Fit exact trihedral superellipsoid frame `(O, a_0, a_1, a_2)` when `n == 3` and
    // boundary arcs satisfy `arc_mid - O = 2 * 2^(-1/super_r) * (chord_mid - O)`.
    let tri_frame: Option<(Vec3, [Vec3; 3])> = if n == 3 && (super_r - 1.0).abs() > 1e-3 {
        let s = 2.0 * (2.0_f64.powf(-1.0 / super_r));
        if (s - 1.0).abs() > 1e-4 {
            let mut origins: SmallVec<[Vec3; 3]> = SmallVec::new();
            for i in 0..3 {
                let chord_mid = (bound_pos[i] + bound_pos[(i + 1) % 3]) * 0.5;
                let arc_mid = sample_chain(i, 0.5);
                let chord_len = (bound_pos[(i + 1) % 3] - bound_pos[i]).len();
                if (arc_mid - chord_mid).len() > 1e-6 * chord_len.max(1e-9) {
                    origins.push((chord_mid * s - arc_mid) * (1.0 / (s - 1.0)));
                }
            }
            if origins.len() == 3 {
                let o = (origins[0] + origins[1] + origins[2]) * (1.0 / 3.0);
                let axes = [bound_pos[0] - o, bound_pos[1] - o, bound_pos[2] - o];
                let scale = axes[0].len().max(axes[1].len()).max(axes[2].len()).max(1e-9);
                let max_spread = origins.iter().map(|&p| (p - o).len()).fold(0.0_f64, f64::max);
                let det = axes[0].dot(axes[1].cross(axes[2])).abs();
                let prod_len = axes[0].len() * axes[1].len() * axes[2].len();
                if max_spread <= 0.15 * scale && prod_len > 1e-12 && det > 1e-4 * prod_len {
                    Some((o, axes))
                } else {
                    None
                }
            } else {
                None
            }
        } else {
            None
        }
    } else {
        None
    };

    // For cube corner (n=3) of radius w: bulge_avg = w*(sqrt(2)-1)/3; sphere center
    // sits at (1/sqrt(3) - 1/3)*w above bound_center along (1,1,1), ratio ~1.7673.
    let center_seed = if let Some((o, axes)) = tri_frame {
        let k = 3.0_f64.powf(-1.0 / super_r.max(0.05));
        o + (axes[0] + axes[1] + axes[2]) * k
    } else {
        bound_center + bulge_avg * 1.76733
    };
    let center_idx = out.add_vert(center_seed);

    let mut grid = SectorGrid::new(n, 2);
    for i in 0..n {
        grid.set(i, 0, 0, bound_pos[i]);
        grid.set(i, 0, 1, sample_chain(i, 0.5));
    }
    grid.set(0, 1, 1, center_seed);
    grid.copy_equiv();

    while grid.seg < segments {
        let ns = grid.seg;
        let ns2 = ns / 2;
        let ns_out = 2 * ns;
        let mut outg = SectorGrid::new(n, ns_out);
        for i in 0..n {
            outg.set(i, 0, 0, grid.get(i, 0, 0));
            for k in 1..ns {
                let co = grid.get(i, 0, k);
                let acc = grid.get(i, 0, k - 1) + grid.get(i, 0, k + 1) - co * 2.0;
                outg.set(i, 0, 2 * k, co - acc * (1.0 / 6.0));
            }
        }
        for i in 0..n {
            let mut k = 1usize;
            while k < ns_out {
                let mut co = sample_chain(i, k as f64 / ns_out as f64);
                let acc = outg.get_canon(i, 0, k - 1) + outg.get_canon(i, 0, k + 1) - co * 2.0;
                co = co - acc * (1.0 / 6.0);
                outg.set_canon(i, 0, k, co);
                k += 2;
            }
        }
        outg.copy_equiv();
        for i in 0..n {
            for k in 0..ns {
                let p = outg.get_canon(i, 0, 2 * k);
                grid.set(i, 0, k, p);
            }
        }
        grid.copy_equiv();
        for i in 0..n {
            for j in 0..ns2 {
                for k in 0..ns2 {
                    let p = sg_avg4(grid.get(i, j, k), grid.get(i, j, k + 1), grid.get(i, j + 1, k), grid.get(i, j + 1, k + 1));
                    outg.set(i, 2 * j + 1, 2 * k + 1, p);
                }
            }
        }
        for i in 0..n {
            for j in 0..ns2 {
                for k in 1..=ns2 {
                    let p = sg_avg4(grid.get(i, j, k), grid.get(i, j + 1, k), outg.get_canon(i, 2 * j + 1, 2 * k - 1), outg.get_canon(i, 2 * j + 1, 2 * k + 1));
                    outg.set(i, 2 * j + 1, 2 * k, p);
                }
            }
        }
        for i in 0..n {
            for j in 1..ns2 {
                for k in 0..ns2 {
                    let p = sg_avg4(grid.get(i, j, k), grid.get(i, j, k + 1), outg.get_canon(i, 2 * j - 1, 2 * k + 1), outg.get_canon(i, 2 * j + 1, 2 * k + 1));
                    outg.set(i, 2 * j, 2 * k + 1, p);
                }
            }
        }
        for i in 0..n {
            for j in 1..ns2 {
                for k in 1..=ns2 {
                    let co1 = sg_avg4(outg.get_canon(i, 2 * j, 2 * k - 1), outg.get_canon(i, 2 * j, 2 * k + 1), outg.get_canon(i, 2 * j - 1, 2 * k), outg.get_canon(i, 2 * j + 1, 2 * k));
                    let co2 = sg_avg4(outg.get_canon(i, 2 * j - 1, 2 * k - 1), outg.get_canon(i, 2 * j + 1, 2 * k - 1), outg.get_canon(i, 2 * j - 1, 2 * k + 1), outg.get_canon(i, 2 * j + 1, 2 * k + 1));
                    let p = co1 - co2 * 0.25 + grid.get(i, j, k) * 0.25;
                    outg.set(i, 2 * j, 2 * k, p);
                }
            }
        }
        outg.copy_equiv();
        let gamma = sabin_gamma(n);
        let mut co1 = Vec3::ZERO;
        let mut co2 = Vec3::ZERO;
        for i in 0..n {
            co1 += outg.get(i, ns, ns - 1);
            co2 += outg.get(i, ns - 1, ns - 1);
            co2 += outg.get(i, ns - 1, ns + 1);
        }
        let center_co = co1 * (1.0 / n as f64) - co2 * (gamma / (2.0 * n as f64)) + grid.get(0, ns2, ns2) * gamma;
        for i in 0..n {
            outg.set(i, ns, ns, center_co);
        }
        for i in 0..n {
            for k in 0..=ns_out {
                let p = sample_chain(i, k as f64 / ns_out as f64);
                outg.set(i, 0, k, p);
                if k >= ns && k < ns_out {
                    outg.set((i + 1) % n, ns_out - k, 0, p);
                }
            }
        }
        outg.copy_equiv();
        grid = outg;
    }
    if grid.seg != segments {
        grid = interp_vmesh(&grid, segments, bound_pos, center_seed, super_r);
    }
    if let Some((o, axes)) = tri_frame {
        // Project interior grid vertices radially onto `u0^r + u1^r + u2^r = 1` in the
        // affine `[a_0, a_1, a_2]` basis so Catmull-Clark does not sag inward on curved profiles.
        let c0 = axes[1].cross(axes[2]);
        let c1 = axes[2].cross(axes[0]);
        let c2 = axes[0].cross(axes[1]);
        let det = axes[0].dot(c0);
        if det.abs() > 1e-18 {
            let inv_det = 1.0 / det;
            let seg = grid.seg;
            for i in 0..n {
                for j in 1..=seg / 2 {
                    for k in 1..=(seg / 2 + (seg % 2)) {
                        let d = grid.get(i, j, k) - o;
                        let u0 = d.dot(c0) * inv_det;
                        let u1 = d.dot(c1) * inv_det;
                        let u2 = d.dot(c2) * inv_det;
                        if u0 >= -1e-6 && u1 >= -1e-6 && u2 >= -1e-6 {
                            let (a0, a1, a2) = (u0.max(0.0), u1.max(0.0), u2.max(0.0));
                            let sum_r = a0.powf(super_r) + a1.powf(super_r) + a2.powf(super_r);
                            let norm_r = sum_r.powf(1.0 / super_r);
                            if norm_r > 1e-12 {
                                let inv_n = 1.0 / norm_r;
                                let p = o + axes[0] * (a0 * inv_n) + axes[1] * (a1 * inv_n) + axes[2] * (a2 * inv_n);
                                grid.set(i, j, k, p);
                            }
                        }
                    }
                }
            }
            grid.copy_equiv();
        }
    }
    emit_sector_grid_faces(out, &grid, sector_chains, center_idx)
}

fn emit_sector_grid_faces(
    out: &mut PolyMesh,
    grid: &SectorGrid,
    sector_chains: &[SmallVec<[usize; 8]>],
    center_idx: usize,
) -> Vec<SmallVec<[usize; 4]>> {
    let n = grid.n;
    let seg = grid.seg;
    let ns2 = seg / 2;
    if seg % 2 == 0 {
        out.verts[center_idx] = grid.get(0, ns2, ns2);
    }
    let mut cache: std::collections::BTreeMap<(usize, usize, usize), usize> = std::collections::BTreeMap::new();
    let resolve = |out: &mut PolyMesh,
                   cache: &mut std::collections::BTreeMap<(usize, usize, usize), usize>,
                   grid: &SectorGrid,
                   i: usize,
                   j: usize,
                   k: usize|
     -> usize {
        if seg % 2 == 0 && j == ns2 && k == ns2 {
            return center_idx;
        }
        let (ci, cj, ck) = grid.canon(i, j, k);
        if cj == 0 {
            return sector_chains[(ci + 1) % n][ck];
        }
        if ck == 0 {
            return sector_chains[ci][seg - cj];
        }
        if let Some(&idx) = cache.get(&(ci, cj, ck)) {
            return idx;
        }
        let idx = out.add_vert(grid.get(ci, cj, ck));
        cache.insert((ci, cj, ck), idx);
        idx
    };
    let mut faces: Vec<SmallVec<[usize; 4]>> = Vec::new();
    let k_max = ns2 + (seg % 2);
    for i in 0..n {
        for j in 0..ns2 {
            for k in 0..k_max {
                let corners = [
                    resolve(out, &mut cache, &grid, i, j, k),
                    resolve(out, &mut cache, &grid, i, j + 1, k),
                    resolve(out, &mut cache, &grid, i, j + 1, k + 1),
                    resolve(out, &mut cache, &grid, i, j, k + 1),
                ];
                let mut quad: SmallVec<[usize; 4]> = SmallVec::new();
                for &idx in &corners {
                    if quad.last().copied() != Some(idx) {
                        quad.push(idx);
                    }
                }
                if quad.len() > 1 && quad.first() == quad.last() {
                    quad.pop();
                }
                if quad.len() >= 3 {
                    faces.push(quad);
                }
            }
        }
    }
    if seg % 2 == 1 {
        // Odd segment counts close with a center ngon ring (distinct
        // center verts per sector), emitted in reverse sector order.
        let mut ngon: SmallVec<[usize; 4]> = SmallVec::new();
        for i in (0..n).rev() {
            let idx = resolve(out, &mut cache, &grid, i, ns2, ns2);
            if ngon.last().copied() != Some(idx) {
                ngon.push(idx);
            }
        }
        if ngon.len() > 1 && ngon.first() == ngon.last() {
            ngon.pop();
        }
        if ngon.len() >= 3 {
            faces.push(ngon);
        }
    }
    faces
}

enum VertexPatch {
    /// `M_POLY`: flat polygon over the boundary loop (patch order).
    Poly(Vec<usize>),
    /// Sector-grid patch (Levin `cubic_subdiv` port, all segment counts
    /// via pow2 subdivision + `interp_vmesh` resampling):
    /// prebuilt faces referencing boundary verts plus new interior verts.
    SectorGrid { faces: Vec<SmallVec<[usize; 4]>> },
}

/// Bevel selected vertices only (Blender affect-type "Vertices", kernel K16).
/// `verts` are mesh vertex indices; boundary points land on every incident
/// edge at distance `width` from the vertex (clamped so two selected ends of
/// an edge meet at most at its midpoint). `super_r` is the superellipse
/// profile exponent (1 = line chamfer, 2 = circular, >2 bulging).
pub fn bevel_vertices(
    mesh: &PolyMesh,
    verts: &[usize],
    width: f64,
    segments: usize,
    super_r: f64,
    op_id: u32,
) -> Result<PolyMesh, String> {
    bevel_vertices_with_warning(mesh, verts, width, segments, super_r, false, op_id).map(|(m, _)| m)
}

/// [`bevel_vertices`] with a non-fatal warning (e.g. width clamped to fit).
pub fn bevel_vertices_with_warning(
    mesh: &PolyMesh,
    verts: &[usize],
    width: f64,
    segments: usize,
    super_r: f64,
    harden_normals: bool,
    op_id: u32,
) -> Result<(PolyMesh, Option<String>), String> {
    if !super_r.is_finite() || super_r <= 0.0 {
        return Err(format!(
            "[CHECK] bevel_vertices super_r must be finite and > 0 (got {super_r})"
        ));
    }
    // Audit A11: validate width and selection before the tiny-width
    // early return (previously NaN width slipped past `width <= 1e-7`
    // and out-of-range indices were silently cloned back).
    if !width.is_finite() || width < 0.0 {
        return Err(format!(
            "[CHECK] bevel_vertices width must be finite and >= 0 (got {width})"
        ));
    }
    if verts.is_empty() {
        return Err("[CHECK] bevel_vertices: no vertices selected".into());
    }
    let mut sel: Vec<usize> = Vec::with_capacity(verts.len());
    for &vi in verts {
        if vi >= mesh.verts.len() {
            return Err(format!(
                "[CHECK] bevel_vertices: vertex index {vi} out of range (mesh has {} verts)",
                mesh.verts.len()
            ));
        }
        if !sel.contains(&vi) {
            sel.push(vi);
        }
    }
    if width <= 1e-7 {
        return Ok((mesh.clone(), None));
    }
    let mut warnings: Vec<String> = Vec::new();
    let clamped_segs = segments.clamp(1, 128);
    if segments != clamped_segs {
        warnings.push(format!(
            "bevel_vertices: segs={segments} clamped to {clamped_segs} (supported range 1..=128)"
        ));
    }
    let (mut out, inner) = bevel_vertices_unchecked(mesh, &sel, width, clamped_segs, super_r, op_id)?;
    if harden_normals {
        for face in &mut out.faces {
            if face.has_tag("bevel_vertex") {
                face.add_tag("flat_shaded");
            }
        }
    }
    if let Some(w) = inner {
        warnings.push(w);
    }
    let warning = if warnings.is_empty() {
        None
    } else {
        Some(warnings.join("; "))
    };
    // Same never-trade-a-closed-solid guard as the edge bevel entry.
    let before = crate::invariants::MeshInvariants::compute(mesh);
    if before.watertight && before.non_manifold_edges == 0 {
        let after = crate::invariants::MeshInvariants::compute(&out);
        if !after.watertight || after.non_manifold_edges > 0 {
            let room = warning
                .as_deref()
                .filter(|w| w.contains("width=") && w.contains("clamped to"))
                .map(|_| " (there is almost no room between these edges)")
                .unwrap_or("");
            return Err(format!(
                "bevel_vertices: width={width} would leave an open surface ({} boundary, {} non-manifold edges){room}; \
                 use a smaller width or select fewer vertices",
                after.boundary_edges, after.non_manifold_edges
            ));
        }
        if warning
            .as_deref()
            .is_some_and(|w| w.contains("width=") && w.contains("clamped to"))
        {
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
                        "bevel_vertices: width={width} folds faces through each other{near} (there is almost no room between \
                         these edges); use a smaller width or select fewer vertices"
                    ));
                }
            }
        }
    }
    Ok((out, warning))
}

fn bevel_vertices_unchecked(
    mesh: &PolyMesh,
    verts: &[usize],
    width: f64,
    segments: usize,
    super_r: f64,
    op_id: u32,
) -> Result<(PolyMesh, Option<String>), String> {
    let sel_set: HashSet<usize> = verts.iter().copied().collect();

    // Incident edges per vertex (from face edges present in the adjacency).
    let adj = mesh.build_adjacency();
    let mut neighbors: Vec<Vec<usize>> = vec![Vec::new(); mesh.verts.len()];
    for &(u, v) in adj.edge_faces.keys() {
        neighbors[u].push(v);
        neighbors[v].push(u);
    }

    // Global collision clamp (`vertex_collide_offset` + `bevel_limit_offset`
    // for affect-vertices): an edge whose both ends are selected allows at
    // most half its length per end; a single selected end allows the length.
    let mut w_eff = width;
    for &vi in &sel_set {
        let p = mesh.verts[vi];
        for &u in &neighbors[vi] {
            let len = (mesh.verts[u] - p).len();
            if len <= 1e-12 {
                continue;
            }
            let kb = if sel_set.contains(&u) { 1.0 } else { 0.0 };
            // ka == 1 for this (selected) end.
            w_eff = w_eff.min(len / (1.0 + kb));
        }
    }
    let mut warnings: Vec<String> = Vec::new();
    if w_eff < width - 1e-9 {
        warnings.push(format!(
            "bevel_vertices: width={width} clamped to {w_eff:.4} to fit edge geometry"
        ));
    }

    let mut out = PolyMesh::new();
    out.materials = mesh.materials.clone();
    out.surfaces = mesh.surfaces.clone();
    out.smooth_angle_deg = mesh.smooth_angle_deg;
    out.weighted_normals = mesh.weighted_normals;

    // Per-vertex incident face records: (fi, prev_v, next_v).
    let mut v_inc: Vec<Vec<(usize, usize, usize)>> = vec![Vec::new(); mesh.verts.len()];
    for (fi, f) in mesh.faces.iter().enumerate() {
        let n = f.verts.len();
        for i in 0..n {
            let v = f.verts[i];
            let prev = f.verts[(i + n - 1) % n];
            let next = f.verts[(i + 1) % n];
            v_inc[v].push((fi, prev, next));
        }
    }

    let mut face_corner_map: HashMap<(usize, usize), SmallVec<[usize; 8]>> = HashMap::new();
    let mut patches: Vec<VertexPatch> = Vec::new();
    let mut beveled_any = false;
    let profile_samples = bevel_profile_samples(segments, super_r);

    for (vi, &p) in mesh.verts.iter().enumerate() {
        let inc = &v_inc[vi];
        if !sel_set.contains(&vi) || inc.len() < 2 {
            let nvi = out.add_vert(p);
            for &(fi, _, _) in inc {
                face_corner_map.insert((fi, vi), smallvec![nvi]);
            }
            continue;
        }

        // Cyclic face fan around `vi` via half-edge pairing (as in the
        // general edge path); non-cyclic fans are left unbeveled.
        let mut by_prev: HashMap<usize, (usize, usize)> = HashMap::with_capacity(inc.len());
        let mut fan_valid = true;
        for &(fi, prev_v, next_v) in inc {
            if by_prev.insert(prev_v, (fi, next_v)).is_some() {
                fan_valid = false;
                break;
            }
        }
        let mut fan: Vec<(usize, usize, usize)> = Vec::with_capacity(inc.len());
        if fan_valid {
            let (start_fi, start_prev, start_next) = inc[0];
            let (mut cur_fi, mut cur_prev, mut cur_next) = (start_fi, start_prev, start_next);
            for _ in 0..inc.len() {
                fan.push((cur_fi, cur_prev, cur_next));
                if let Some(&(nfi, nnext)) = by_prev.get(&cur_next) {
                    cur_prev = cur_next;
                    cur_fi = nfi;
                    cur_next = nnext;
                } else {
                    fan_valid = false;
                    break;
                }
            }
            if cur_fi != start_fi || fan.len() != inc.len() {
                fan_valid = false;
            }
        }
        if !fan_valid {
            let nvi = out.add_vert(p);
            for &(fi, _, _) in inc {
                face_corner_map.insert((fi, vi), smallvec![nvi]);
            }
            continue;
        }

        let d = fan.len();
        if d < 2 {
            let nvi = out.add_vert(p);
            for &(fi, _, _) in inc {
                face_corner_map.insert((fi, vi), smallvec![nvi]);
            }
            continue;
        }

        // Boundary verts: one per spoke, slid along the edge by `w_eff`
        // (`slide_dist`, capped just short of the far end).
        let mut bound: Vec<usize> = Vec::with_capacity(d);
        let mut bound_pos: Vec<Vec3> = Vec::with_capacity(d);
        for k in 0..d {
            let spoke = fan[k].2;
            let dir = mesh.verts[spoke] - p;
            let len = dir.len();
            let slide = if len > 1e-12 {
                w_eff.min(len * (1.0 - 1e-9))
            } else {
                0.0
            };
            let bp = if len > 1e-12 {
                p + dir * (slide / len)
            } else {
                p
            };
            bound.push(out.add_vert(bp));
            bound_pos.push(bp);
        }

        // Boundary arcs per sector: face fan[k] runs from spoke k-1 to spoke
        // k, so its arc goes B[k-1] -> B[k] with the original vertex as the
        // profile middle (unit-square map over superellipse samples).
        let mut sector_chains: Vec<SmallVec<[usize; 8]>> = Vec::with_capacity(d);
        for k in 0..d {
            let prev_k = (k + d - 1) % d;
            let (va, vb) = (bound_pos[prev_k], bound_pos[k]);
            let mut chain: SmallVec<[usize; 8]> = smallvec![bound[prev_k]];
            for &(s, c) in profile_samples.iter().skip(1).take(profile_samples.len() - 2) {
                let co = va * (1.0 - c) + vb * (1.0 - s) + p * (c + s - 1.0);
                chain.push(out.add_vert(co));
            }
            chain.push(bound[k]);
            face_corner_map.insert((fan[k].0, vi), chain.clone());
            sector_chains.push(chain);
        }
        beveled_any = true;

        if d == 2 {
            // M_NONE: incident faces carry the profile; no patch face.
            continue;
        }

        // Patch loop in patch order (opposes every incident face chain):
        // sectors are traversed in reverse sector order, each arc reversed.
        let mut loop_pts: Vec<usize> = Vec::new();
        for k in (0..d).rev() {
            let chain = &sector_chains[k];
            for &idx in chain.iter().rev().take(chain.len() - 1) {
                loop_pts.push(idx);
            }
        }

        if segments == 1 {
            patches.push(VertexPatch::Poly(loop_pts));
        } else {
            let bound_center = bound_pos
                .iter()
                .fold(Vec3::ZERO, |acc, &bp| acc + bp)
                * (1.0 / d as f64);
            let fullness = vertex_bevel_fullness(segments, super_r);
            let center_pos = bound_center + (p - bound_center) * fullness;
            let center = out.add_vert(center_pos);
            let faces = build_sector_patch(
                &mut out,
                &bound_pos,
                &sector_chains,
                p,
                center_pos,
                center,
                segments,
                super_r,
            );
            patches.push(VertexPatch::SectorGrid { faces });
        }
    }

    if !beveled_any {
        return Err(
            "[CHECK] bevel_vertices: no selected vertex could be beveled \
             (each needs >= 2 incident edges in a single face fan)"
                .into(),
        );
    }

    // Emit original faces with their corner chains substituted.
    for (fi, f) in mesh.faces.iter().enumerate() {
        let mut new_fv: SmallVec<[usize; 4]> = SmallVec::with_capacity(f.verts.len() + 4);
        for &v in &f.verts {
            if let Some(nvs) = face_corner_map.get(&(fi, v)) {
                for &nvi in nvs {
                    if new_fv.last().copied() != Some(nvi) {
                        new_fv.push(nvi);
                    }
                }
            }
        }
        if new_fv.len() > 1 && new_fv.first() == new_fv.last() {
            new_fv.pop();
        }
        if new_fv.len() >= 3 {
            let out_fi = out.add_face_with_tags(new_fv, op_id, Some(f.lineage), &f.tags);
            out.faces[out_fi].mat_id = f.mat_id;
            out.faces[out_fi].surface = f.surface;
        }
    }

    // Emit vertex patches.
    for patch in &patches {
        match patch {
            VertexPatch::Poly(loop_pts) => {
                let mut poly: SmallVec<[usize; 4]> = SmallVec::new();
                for &idx in loop_pts {
                    if poly.last().copied() != Some(idx) {
                        poly.push(idx);
                    }
                }
                if poly.len() > 1 && poly.first() == poly.last() {
                    poly.pop();
                }
                if poly.len() >= 3 {
                    out.add_face(poly, op_id, Some("bevel_vertex"));
                }
            }
            VertexPatch::SectorGrid { faces } => {
                for f in faces {
                    let mut quad: SmallVec<[usize; 4]> = SmallVec::new();
                    for &idx in f.iter() {
                        if quad.last().copied() != Some(idx) {
                            quad.push(idx);
                        }
                    }
                    if quad.len() > 1 && quad.first() == quad.last() {
                        quad.pop();
                    }
                    if quad.len() >= 3 {
                        out.add_face(quad, op_id, Some("bevel_vertex"));
                    }
                }
            }
        }
    }

    let weld_eps = (mesh.aabb().size().len() * 1e-8).clamp(1e-12, 1e-7);
    out.weld_and_clean(weld_eps);
    out.ensure_outward_winding();

    // Tag planar new faces with exact `AnalyticSurface::Plane` (as the
    // general edge path does), so flat patches lift cleanly to analytic STEP.
    let planarity_tol = (out.aabb().size().len() * 1e-5).max(1e-7);
    for fi in 0..out.faces.len() {
        if out.faces[fi].surface.is_some() || out.faces[fi].verts.len() < 3 {
            continue;
        }
        let fnrm = out.face_normal(fi);
        if fnrm.len_sq() < 0.5 {
            continue;
        }
        let p0 = out.verts[out.faces[fi].verts[0]];
        let is_planar = out.faces[fi]
            .verts
            .iter()
            .all(|&vi| (out.verts[vi] - p0).dot(fnrm).abs() <= planarity_tol);
        if is_planar {
            let sid = out.add_surface(AnalyticSurface::plane(p0, fnrm));
            out.faces[fi].surface = Some(SurfaceRef::new(sid, true));
        }
    }

    Ok((
        out,
        if warnings.is_empty() {
            None
        } else {
            Some(warnings.join("; "))
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn corner_index(mesh: &PolyMesh, x: f64, y: f64, z: f64) -> usize {
        mesh.verts
            .iter()
            .position(|p| (p.x - x).abs() < 1e-12 && (p.y - y).abs() < 1e-12 && (p.z - z).abs() < 1e-12)
            .expect("corner exists")
    }

    fn assert_watertight(mesh: &PolyMesh) {
        let inv = crate::invariants::MeshInvariants::compute(mesh);
        assert!(inv.watertight, "not watertight: {inv:?}");
        assert_eq!(inv.non_manifold_edges, 0, "non-manifold: {inv:?}");
    }

    fn has_vert_near(mesh: &PolyMesh, p: Vec3, tol: f64) -> bool {
        mesh.verts.iter().any(|&v| (v - p).len() < tol)
    }

    #[test]
    fn bevel_vertices_cube_corner_seg1_exact_chamfer() {
        let mesh = crate::core::primitives::make_box(2.0, 2.0, 2.0, 1);
        let v = corner_index(&mesh, 1.0, 1.0, 1.0);
        let out = bevel_vertices(&mesh, &[v], 0.5, 1, 2.0, 1).unwrap();
        assert_watertight(&out);
        // Removed tetrahedron: apex (1,1,1), legs 0.5 along each edge.
        let expected_vol = 8.0 - 0.5f64.powi(3) / 6.0;
        assert!(
            (out.signed_volume() - expected_vol).abs() < 1e-9,
            "vol {} != {expected_vol}",
            out.signed_volume()
        );
        // The sharp vertex itself is gone (discriminative vs no-op).
        assert!(!has_vert_near(&out, Vec3::new(1.0, 1.0, 1.0), 1e-9));
        // Patch is the chamfer triangle on the three slide points, facing out.
        let patch = out
            .faces
            .iter()
            .filter(|f| f.has_tag("bevel_vertex"))
            .find(|f| f.verts.len() == 3)
            .expect("seg1 chamfer patch triangle");
        let mut pts: Vec<Vec3> = patch.verts.iter().map(|&i| out.verts[i]).collect();
        pts.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
        let expected = [
            Vec3::new(0.5, 1.0, 1.0),
            Vec3::new(1.0, 0.5, 1.0),
            Vec3::new(1.0, 1.0, 0.5),
        ];
        for (got, want) in pts.iter().zip(expected.iter()) {
            assert!(
                (*got - *want).len() < 1e-12,
                "patch vert {got:?} != {want:?}"
            );
        }
        let fi = out.faces.iter().position(|f| std::ptr::eq(f, patch)).unwrap();
        let n = out.face_normal(fi);
        assert!(
            n.dot(Vec3::new(1.0, 1.0, 1.0)) > 0.9,
            "patch normal {n:?} should face out along the corner diagonal"
        );
    }

    #[test]
    fn bevel_vertices_harden_normals_tags_patch_flat() {
        let mut mesh = crate::core::primitives::make_box(2.0, 2.0, 2.0, 1);
        mesh.smooth_angle_deg = Some(180.0);
        let v = corner_index(&mesh, 1.0, 1.0, 1.0);
        let (out, _) = bevel_vertices_with_warning(&mesh, &[v], 0.5, 4, 2.0, true, 1).unwrap();
        assert_watertight(&out);
        assert!(out.faces.iter().any(|f| f.has_tag("bevel_vertex") && f.has_tag("flat_shaded")), "vertex patch hardened");
        let cn = out.compute_corner_normals();
        for (fi, f) in out.faces.iter().enumerate() {
            if f.has_tag("flat_shaded") {
                let fn0 = out.face_normal(fi);
                assert!(cn[fi].iter().all(|c| (*c - fn0).len() < 1e-12), "hardened patch face {fi} flat");
            }
        }
    }

    #[test]
    fn bevel_vertices_adjacent_corners_clamp_and_meet() {
        let mesh = crate::core::primitives::make_box(2.0, 2.0, 2.0, 1);
        let a = corner_index(&mesh, 1.0, 1.0, 1.0);
        let b = corner_index(&mesh, 1.0, 1.0, -1.0);
        let (out, warn) = bevel_vertices_with_warning(&mesh, &[a, b], 1.5, 1, 2.0, false, 1).unwrap();
        let warn = warn.expect("width must be clamped (edge length 2, both ends selected)");
        assert!(warn.contains("width=1.5 clamped to 1.0000"), "warn={warn}");
        assert_watertight(&out);
        // Two disjoint corner tetrahedra of leg 1 (they share only the
        // midpoint (1,1,0) of the common edge).
        let expected_vol = 8.0 - 2.0 * (1.0f64 / 6.0);
        assert!(
            (out.signed_volume() - expected_vol).abs() < 1e-9,
            "vol {} != {expected_vol}",
            out.signed_volume()
        );
        // The two slide points meet and weld into exactly one vertex.
        let near_mid = out
            .verts
            .iter()
            .filter(|p| (**p - Vec3::new(1.0, 1.0, 0.0)).len() < 1e-9)
            .count();
        assert_eq!(near_mid, 1, "slide points should weld at the edge midpoint");
    }

    #[test]
    fn bevel_vertices_seg4_circle_fullness_center_and_arc() {
        let mesh = crate::core::primitives::make_box(2.0, 2.0, 2.0, 1);
        let v = corner_index(&mesh, 1.0, 1.0, 1.0);
        let w = 0.6;
        let seg4 = bevel_vertices(&mesh, &[v], w, 4, 2.0, 1).unwrap();
        assert_watertight(&seg4);
        // Boundverts B_i on the three edges; fullness(4, circle) = 0.551
        // seeds cubic_subdiv before the Sabin gamma center adjustment moves the
        // final center between fullness_center and centroid (within ~0.05).
        let b1 = Vec3::new(1.0 - w, 1.0, 1.0);
        let b2 = Vec3::new(1.0, 1.0 - w, 1.0);
        let b3 = Vec3::new(1.0, 1.0, 1.0 - w);
        let centroid = (b1 + b2 + b3) * (1.0 / 3.0);
        let center = centroid + (Vec3::new(1.0, 1.0, 1.0) - centroid) * 0.551;
        assert!(
            has_vert_near(&seg4, center, 0.05),
            "Sabin center near fullness center {center:?} missing"
        );
        // Boundary arc midpoint on the z=1 face (superellipse unit-square
        // map at s=c=cos45): va*(1-c) + vb*(1-s) + v*(c+s-1).
        let q = std::f64::consts::FRAC_1_SQRT_2;
        let arc_mid = b1 * (1.0 - q) + b2 * (1.0 - q) + Vec3::new(1.0, 1.0, 1.0) * (2.0 * q - 1.0);
        assert!(
            has_vert_near(&seg4, arc_mid, 1e-9),
            "arc midpoint {arc_mid:?} missing"
        );
        // Rounded patch hugs the corner, so less volume is removed than the
        // flat seg-1 chamfer at the same width (but something still removed).
        let seg1 = bevel_vertices(&mesh, &[v], w, 1, 2.0, 1).unwrap();
        assert!(
            seg4.signed_volume() > seg1.signed_volume() + 1e-6,
            "seg4 vol {} should exceed seg1 vol {}",
            seg4.signed_volume(),
            seg1.signed_volume()
        );
        assert!(seg4.signed_volume() < 8.0);
        // Line profile (r=1): straight arcs + fullness 0, so the multi-seg
        // patch is the same surface as the seg-1 chamfer (triangulated fan).
        let line4 = bevel_vertices(&mesh, &[v], w, 4, 1.0, 1).unwrap();
        assert_watertight(&line4);
        assert!(
            (line4.signed_volume() - seg1.signed_volume()).abs() < 1e-9,
            "line vol {} != seg1 vol {}",
            line4.signed_volume(),
            seg1.signed_volume()
        );
        assert!(has_vert_near(&line4, centroid, 1e-9), "line center = centroid");
        // Verify M_ADJ concentric quad rings exist on seg=4 patch.
        let patch_quads = seg4
            .faces
            .iter()
            .filter(|f| f.has_tag("bevel_vertex") && f.verts.len() == 4)
            .count();
        assert!(patch_quads >= 12, "seg=4 vertex bevel must emit M_ADJ quad rings, got {patch_quads}");
        // Sector-grid counts match Blender `cubic_subdiv` canonical slots:
        // seg2 patch = boundary 6 + center 1 (total 14 with cube corners),
        // seg8 patch = 61 canonical verts (total 68).
        let seg2 = bevel_vertices(&mesh, &[v], w, 2, 2.0, 1).unwrap();
        assert_watertight(&seg2);
        assert_eq!(seg2.verts.len(), 14, "seg2 sector-grid total verts");
        let seg8 = bevel_vertices(&mesh, &[v], w, 8, 2.0, 1).unwrap();
        assert_watertight(&seg8);
        assert_eq!(seg8.verts.len(), 68, "seg8 sector-grid total verts");
        // Non-pow2 segments go through interp_vmesh resampling.
        // Canonical-slot counts (Blender mesh_vert_canon/is_canon):
        // total = 7 cube corners + chain verts + interior canonical
        // slots: seg3 = 7+9+3 (19), seg5 = 7+15+12 (34),
        // seg6 = 7+18+18+1 center (44), seg7 = 7+21+27 (55).
        for (seg, want) in [(3usize, 19usize), (5, 34), (6, 44), (7, 55)] {
            let out = bevel_vertices(&mesh, &[v], w, seg, 2.0, 1).unwrap_or_else(|err| panic!("seg{seg}: {err}"));
            assert_watertight(&out);
            assert_eq!(out.verts.len(), want, "seg{seg} sector-grid total verts");
            // Blender 5.1 differential volumes for this fixture:
            // seg3 7.991488, seg5 7.992765, seg6 7.992749, seg7 7.992914.
            let vol = out.signed_volume();
            assert!((vol - 7.992).abs() < 0.01, "seg{seg} volume {vol} vs Blender ~7.992");
        }
    }

    #[test]
    fn bevel_vertices_two_edge_vertex_has_no_patch_face() {
        // Pillow of two triangles: vertex 0 has exactly two incident edges
        // (Blender M_NONE case); its profile points go into both faces and
        // no patch face is emitted.
        let mut mesh = PolyMesh::new();
        let v0 = mesh.add_vert(Vec3::new(0.0, 0.0, 0.0));
        let va = mesh.add_vert(Vec3::new(2.0, 0.0, 0.0));
        let vb = mesh.add_vert(Vec3::new(0.0, 2.0, 0.0));
        mesh.add_face(smallvec![v0, va, vb], 1, Some("a"));
        mesh.add_face(smallvec![vb, va, v0], 1, Some("b"));
        let out = bevel_vertices(&mesh, &[v0], 0.5, 2, 2.0, 1).unwrap();
        assert_watertight(&out);
        assert!(
            out.faces.iter().all(|f| !f.has_tag("bevel_vertex")),
            "two-edge vertex must not emit a patch face"
        );
        // Boundverts at distance 0.5 along both edges + profile midpoint.
        assert!(has_vert_near(&out, Vec3::new(0.5, 0.0, 0.0), 1e-12));
        assert!(has_vert_near(&out, Vec3::new(0.0, 0.5, 0.0), 1e-12));
        let q = std::f64::consts::FRAC_1_SQRT_2;
        let mid = Vec3::new(0.5, 0.0, 0.0) * (1.0 - q)
            + Vec3::new(0.0, 0.5, 0.0) * (1.0 - q)
            + Vec3::ZERO * (2.0 * q - 1.0);
        assert!(has_vert_near(&out, mid, 1e-12), "profile midpoint {mid:?} missing");
        assert!(!has_vert_near(&out, Vec3::ZERO, 1e-9), "original vertex gone");
    }

    #[test]
    fn bevel_vertices_validation_and_noop_width() {
        let mesh = crate::core::primitives::make_box(2.0, 2.0, 2.0, 1);
        let v = corner_index(&mesh, 1.0, 1.0, 1.0);
        let err = bevel_vertices(&mesh, &[v], 0.5, 1, 0.0, 1).unwrap_err();
        assert!(err.contains("[CHECK]"), "err={err}");
        let err = bevel_vertices(&mesh, &[], 0.5, 1, 2.0, 1).unwrap_err();
        assert!(err.contains("[CHECK]"), "err={err}");
        let err = bevel_vertices(&mesh, &[usize::MAX], 0.5, 1, 2.0, 1).unwrap_err();
        assert!(err.contains("[CHECK]") && err.contains("out of range"), "err={err}");
        // Isolated vertex: nothing to bevel.
        let mut lone = PolyMesh::new();
        lone.add_vert(Vec3::new(0.0, 0.0, 0.0));
        let err = bevel_vertices(&lone, &[0], 0.5, 1, 2.0, 1).unwrap_err();
        assert!(err.contains("[CHECK]"), "err={err}");
        // Tiny width is a no-op clone (mirrors the edge bevel entry).
        let out = bevel_vertices(&mesh, &[v], 1e-8, 1, 2.0, 1).unwrap();
        assert_eq!(out.verts.len(), mesh.verts.len());
        assert_eq!(out.faces.len(), mesh.faces.len());
    }

    #[test]
    fn vertex_bevel_fullness_matches_blender_table() {
        assert_eq!(vertex_bevel_fullness(1, 2.0), 0.0);
        assert_eq!(vertex_bevel_fullness(2, 2.0), 0.559);
        assert_eq!(vertex_bevel_fullness(4, 2.0), 0.551);
        assert_eq!(vertex_bevel_fullness(11, 2.0), 0.647);
        assert_eq!(vertex_bevel_fullness(4, 1.0), 0.0);
        // Square profile: regression extrapolates > 1, clamped per deviation note.
        assert_eq!(vertex_bevel_fullness(4, 1e4), 1.0);
    }
}
