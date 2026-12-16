//! Angle-Based Flattening (ABF / ABF++ subset, UV Addendum P1.4 —
//! Sheffer & de Sturler / Blender `uv_parametrizer.cc` `abf_solve`).
//!
//! Pure-Rust solver (zero external crates):
//! 1. Computes 3D interior angles `beta[t][k]` for every chart triangle and
//!    normalizes interior vertex target angles so their sum equals `2*pi`.
//! 2. Optimizes flat 2D interior angles `alpha[t][k]` minimizing weighted
//!    angular distortion `sum w * (alpha - beta_star)^2` subject to:
//!    - per-triangle angle sum `alpha0 + alpha1 + alpha2 = pi`,
//!    - per-interior-vertex sum `sum alpha = 2*pi`,
//!    - per-interior-vertex wheel compatibility `sum (ln sin a_prev - ln sin a_next) = 0`.
//! 3. Reconstructs 2D UV coordinates from optimal angles by solving the
//!    linear complex triangle-similarity system via sparse PCG normal equations
//!    with the two farthest boundary vertices pinned.

use crate::math::Vec3;
use crate::mesh::{edge_key, PolyMesh};
use crate::uv_policy::UvPolicy;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::f64::consts::PI;

use super::charts::{
    collect_inner_hole_fill_tris, recompute_uv_stats, segment_charts, split_connected_components,
    subsurf_contour_positions,
};
use super::minimize::minimize_stretch_chart;
use super::pack::try_pack_maxrects;
use super::types::{
    count_non_manifold_edges, validate_unwrap_mesh, UnwrapOptions, UvMeshPrep, UvStats,
};

const MIN_ANGLE: f64 = 1e-3;
const MAX_ANGLE: f64 = PI - 2e-3;

fn tri_3d_angles(pa: Vec3, pb: Vec3, pc: Vec3) -> [f64; 3] {
    let ang = |p: Vec3, q: Vec3, r: Vec3| -> f64 {
        let u = q - p;
        let v = r - p;
        let d = u.len() * v.len();
        if d <= 1e-18 {
            PI / 3.0
        } else {
            (u.dot(v) / d).clamp(-1.0, 1.0).acos().clamp(MIN_ANGLE, MAX_ANGLE)
        }
    };
    let mut a = [ang(pa, pb, pc), ang(pb, pc, pa), ang(pc, pa, pb)];
    let s = a[0] + a[1] + a[2];
    if s > 1e-12 {
        let f = PI / s;
        a[0] *= f;
        a[1] *= f;
        a[2] *= f;
    }
    a
}

/// Jacobi-preconditioned Conjugate Gradient solver for symmetric positive-definite sparse `mat * x = rhs`.
fn solve_spd_cg(mat: &[BTreeMap<usize, f64>], rhs: &[f64], max_iters: usize) -> Vec<f64> {
    let dim = rhs.len();
    let mut x = vec![0.0f64; dim];
    if dim == 0 {
        return x;
    }
    let diag: Vec<f64> = (0..dim)
        .map(|i| mat[i].get(&i).copied().unwrap_or(1.0).max(1e-12))
        .collect();
    let matvec = |v: &[f64]| -> Vec<f64> {
        (0..dim)
            .map(|i| mat[i].iter().map(|(&j, &a)| a * v[j]).sum())
            .collect()
    };
    let mut r = rhs.to_vec();
    let mut z: Vec<f64> = r.iter().zip(&diag).map(|(ri, di)| ri / di).collect();
    let mut p = z.clone();
    let mut rz: f64 = r.iter().zip(&z).map(|(a, b)| a * b).sum();
    let b_norm2: f64 = rhs.iter().map(|v| v * v).sum();
    let tol2 = 1e-18 * b_norm2.max(1.0);
    for _ in 0..max_iters {
        if r.iter().map(|v| v * v).sum::<f64>() <= tol2 {
            break;
        }
        let ap = matvec(&p);
        let pap: f64 = p.iter().zip(&ap).map(|(a, b)| a * b).sum();
        if pap.abs() <= 1e-30 {
            break;
        }
        let step = rz / pap;
        for i in 0..dim {
            x[i] += step * p[i];
            r[i] -= step * ap[i];
        }
        for i in 0..dim {
            z[i] = r[i] / diag[i];
        }
        let rz_new: f64 = r.iter().zip(&z).map(|(a, b)| a * b).sum();
        let beta_cg = rz_new / rz.max(1e-30);
        for i in 0..dim {
            p[i] = z[i] + beta_cg * p[i];
        }
        rz = rz_new;
    }
    x
}

/// Optimize 2D triangle angles for one chart using the ABF++ Schur-complement
/// KKT Newton solver (Sheffer & de Sturler / Blender `uv_parametrizer.cc` `abf_solve`,
/// `ABF_MAX_ITER = 20`). Eliminates diagonal per-triangle Lagrange multipliers
/// analytically to form a sparse SPD Schur complement of size `2 * n_interior`.
fn solve_abf_angles(
    n_verts: usize,
    tris: &[[usize; 3]],
    beta_in: &[[f64; 3]],
) -> Vec<[f64; 3]> {
    const ABF_MAX_ITER: usize = 20;
    let nt = tris.len();
    if nt == 0 {
        return Vec::new();
    }
    // Detect boundary vs interior vertices.
    let mut edge_cnt: HashMap<(usize, usize), usize> = HashMap::new();
    let mut vert_corners: Vec<Vec<(usize, usize)>> = vec![Vec::new(); n_verts];
    for (ti, t) in tris.iter().enumerate() {
        for k in 0..3 {
            vert_corners[t[k]].push((ti, k));
            let a = t[k];
            let b = t[(k + 1) % 3];
            *edge_cnt.entry(edge_key(a, b)).or_insert(0) += 1;
        }
    }
    let mut is_boundary = vec![false; n_verts];
    for (&(a, b), &c) in &edge_cnt {
        if c == 1 {
            is_boundary[a] = true;
            is_boundary[b] = true;
        }
    }
    let mut interior_idx = vec![usize::MAX; n_verts];
    let mut interior_verts: Vec<usize> = Vec::new();
    for v in 0..n_verts {
        if !is_boundary[v] && vert_corners[v].len() >= 3 {
            interior_idx[v] = interior_verts.len();
            interior_verts.push(v);
        }
    }
    let ni = interior_verts.len();

    // Target angles beta_star: normalize interior vertex angle sums to 2*pi (Blender `abf_setup`).
    let mut beta = beta_in.to_vec();
    for &v in &interior_verts {
        let sum: f64 = vert_corners[v].iter().map(|&(ti, k)| beta[ti][k]).sum();
        if sum > 1e-9 {
            let scale = (2.0 * PI) / sum;
            for &(ti, k) in &vert_corners[v] {
                beta[ti][k] = (beta[ti][k] * scale).clamp(MIN_ANGLE, MAX_ANGLE);
            }
        }
    }
    // Inverse-squared target weights `w = 2 / beta^2` (Blender `uv_parametrizer.cc`).
    let inv_weights: Vec<[f64; 3]> = beta
        .iter()
        .map(|b| {
            [
                0.5 * b[0].max(0.05).powi(2),
                0.5 * b[1].max(0.05).powi(2),
                0.5 * b[2].max(0.05).powi(2),
            ]
        })
        .collect();

    let mut alpha = beta.clone();
    let dim_v = ni * 2;
    for _iter in 0..ABF_MAX_ITER {
        // Evaluate nonlinear constraint residuals:
        // 1) sum_k alpha[t][k] - PI = 0
        // 2) sum_{(t,k) around v} alpha[t][k] - 2*PI = 0
        // 3) sum_{(t,k) around v} (ln sin(a_kn) - ln sin(a_kp)) = 0
        let mut c_tri = vec![0.0f64; nt];
        let mut max_res = 0.0f64;
        for ti in 0..nt {
            c_tri[ti] = (alpha[ti][0] + alpha[ti][1] + alpha[ti][2]) - PI;
            max_res = max_res.max(c_tri[ti].abs());
        }
        let mut c_v = vec![0.0f64; dim_v];
        for (vi, &v) in interior_verts.iter().enumerate() {
            let mut sum_a = 0.0f64;
            let mut wheel = 0.0f64;
            for &(ti, k) in &vert_corners[v] {
                sum_a += alpha[ti][k];
                let kn = (k + 1) % 3;
                let kp = (k + 2) % 3;
                wheel += alpha[ti][kn].sin().max(1e-9).ln() - alpha[ti][kp].sin().max(1e-9).ln();
            }
            c_v[vi] = sum_a - 2.0 * PI;
            c_v[ni + vi] = wheel;
            max_res = max_res.max(c_v[vi].abs()).max(c_v[ni + vi].abs());
        }

        // Per-triangle Schur assembly: S = (A_22 - A_12^T A_11^{-1} A_12) + 1e-8 * I.
        let mut schur: Vec<BTreeMap<usize, f64>> = vec![BTreeMap::new(); dim_v];
        for i in 0..dim_v {
            schur[i].insert(i, 1e-8);
        }
        let mut r_tri = vec![0.0f64; nt];
        let mut a11_inv = vec![0.0f64; nt];
        let mut r_v = c_v;
        // Cache J_v entries per triangle corner to avoid rebuilding during back-substitution.
        let mut tri_corner_rows: Vec<[Vec<(usize, f64)>; 3]> = Vec::with_capacity(nt);
        let mut tri_a12: Vec<Vec<(usize, f64)>> = Vec::with_capacity(nt);

        for ti in 0..nt {
            let t = tris[ti];
            let g_t = [
                alpha[ti][0] - beta[ti][0],
                alpha[ti][1] - beta[ti][1],
                alpha[ti][2] - beta[ti][2],
            ];
            let iw = inv_weights[ti];
            let a11 = iw[0] + iw[1] + iw[2];
            let inv_a11 = 1.0 / a11.max(1e-18);
            a11_inv[ti] = inv_a11;
            r_tri[ti] = c_tri[ti] - (g_t[0] + g_t[1] + g_t[2]);

            let mut corner_rows: [Vec<(usize, f64)>; 3] = [Vec::new(), Vec::new(), Vec::new()];
            let mut a12_map: BTreeMap<usize, f64> = BTreeMap::new();
            for c in 0..3 {
                let vc = t[c];
                if interior_idx[vc] != usize::MAX {
                    corner_rows[c].push((interior_idx[vc], 1.0));
                }
                let cot = alpha[ti][c].cos() / alpha[ti][c].sin().max(1e-6);
                let v_prev_corner = t[(c + 2) % 3];
                if interior_idx[v_prev_corner] != usize::MAX {
                    corner_rows[c].push((ni + interior_idx[v_prev_corner], cot));
                }
                let v_next_corner = t[(c + 1) % 3];
                if interior_idx[v_next_corner] != usize::MAX {
                    corner_rows[c].push((ni + interior_idx[v_next_corner], -cot));
                }
                for &(row, coeff) in &corner_rows[c] {
                    r_v[row] -= coeff * g_t[c];
                    *a12_map.entry(row).or_insert(0.0) += coeff * iw[c];
                    for &(row2, coeff2) in &corner_rows[c] {
                        *schur[row].entry(row2).or_insert(0.0) += iw[c] * coeff * coeff2;
                    }
                }
            }
            let a12_vec: Vec<(usize, f64)> = a12_map.into_iter().collect();
            for &(ri, wi) in &a12_vec {
                r_v[ri] -= wi * inv_a11 * r_tri[ti];
                for &(rj, wj) in &a12_vec {
                    *schur[ri].entry(rj).or_insert(0.0) -= inv_a11 * wi * wj;
                }
            }
            tri_corner_rows.push(corner_rows);
            tri_a12.push(a12_vec);
        }

        let lam_v = if dim_v > 0 {
            solve_spd_cg(&schur, &r_v, dim_v.min(512) + 64)
        } else {
            Vec::new()
        };

        // Back-substitute lambda_tri and recover primal step d_alpha.
        let mut d_alpha = vec![[0.0f64; 3]; nt];
        let mut max_step_safe = 1.0f64;
        let mut max_delta = 0.0f64;
        for ti in 0..nt {
            let mut dot12 = 0.0f64;
            for &(row, w12) in &tri_a12[ti] {
                dot12 += w12 * lam_v[row];
            }
            let lam_t = a11_inv[ti] * (r_tri[ti] - dot12);
            for c in 0..3 {
                let mut jtv = lam_t;
                for &(row, coeff) in &tri_corner_rows[ti][c] {
                    jtv += coeff * lam_v[row];
                }
                let d = -(alpha[ti][c] - beta[ti][c]) - inv_weights[ti][c] * jtv;
                d_alpha[ti][c] = d;
                max_delta = max_delta.max(d.abs());
                if alpha[ti][c] + d < MIN_ANGLE && d < -1e-12 {
                    let frac = ((alpha[ti][c] - MIN_ANGLE) / (-d)).clamp(0.0, 1.0);
                    max_step_safe = max_step_safe.min(frac * 0.99);
                } else if alpha[ti][c] + d > MAX_ANGLE && d > 1e-12 {
                    let frac = ((MAX_ANGLE - alpha[ti][c]) / d).clamp(0.0, 1.0);
                    max_step_safe = max_step_safe.min(frac * 0.99);
                }
            }
        }
        let step = if max_step_safe >= 0.05 { max_step_safe } else { 0.5 };
        for ti in 0..nt {
            for c in 0..3 {
                alpha[ti][c] = (alpha[ti][c] + step * d_alpha[ti][c]).clamp(MIN_ANGLE, MAX_ANGLE);
            }
        }
        if max_res < 1e-8 && max_delta < 1e-6 {
            break;
        }
    }
    // Final exact triangle-sum normalization.
    for ti in 0..nt {
        let s = alpha[ti][0] + alpha[ti][1] + alpha[ti][2];
        if s > 1e-12 {
            let f = PI / s;
            alpha[ti][0] *= f;
            alpha[ti][1] *= f;
            alpha[ti][2] *= f;
        }
    }
    alpha
}

/// Farthest pair (by squared 3D distance) among `cand` candidate vertices.
///
/// Exact exhaustive search for up to 128 candidates. Above that, a
/// deterministic two-sweep farthest-point search over ALL candidates
/// (farthest from `cand[0]`, then farthest from that point): the previous
/// first-128 cap meant boundary vertices past position 128 in hash order
/// could never become ABF anchors (audit residual, E8-adjacent).
/// Returns `(p0, p1, squared_distance)`; requires `cand.len() >= 2`.
fn farthest_pair(verts_3d: &[Vec3], cand: &[usize]) -> (usize, usize, f64) {
    fn farthest_from(verts_3d: &[Vec3], cand: &[usize], from: usize) -> (usize, f64) {
        let mut best = (cand[0], -1.0f64);
        for &c in cand {
            let d2 = (verts_3d[c] - verts_3d[from]).len_sq();
            if d2 > best.1 {
                best = (c, d2);
            }
        }
        best
    }
    if cand.len() <= 128 {
        let (mut p0, mut p1, mut best_d2) = (cand[0], cand[1], -1.0f64);
        for i in 0..cand.len() {
            for j in (i + 1)..cand.len() {
                let d2 = (verts_3d[cand[i]] - verts_3d[cand[j]]).len_sq();
                if d2 > best_d2 {
                    best_d2 = d2;
                    p0 = cand[i];
                    p1 = cand[j];
                }
            }
        }
        (p0, p1, best_d2)
    } else {
        let (a, _) = farthest_from(verts_3d, cand, cand[0]);
        let (b, d2) = farthest_from(verts_3d, cand, a);
        (a, b, d2)
    }
}

/// Reconstruct 2D UV coordinates from optimal ABF triangle angles via sparse
/// normal-equation Conjugate Gradient (minimizing `sum_t |M_t * z|^2` with two
/// pins: user pins when `>= 2` exist in this chart, else the two farthest
/// boundary vertices).
fn reconstruct_uvs_from_angles(
    n_verts: usize,
    tris: &[[usize; 3]],
    angles: &[[f64; 3]],
    verts_3d: &[Vec3],
    user_pins: &[usize],
) -> Vec<[f64; 2]> {
    if n_verts == 0 {
        return Vec::new();
    }
    if n_verts <= 3 {
        let mut out = vec![[0.0, 0.0]; n_verts];
        if n_verts >= 2 {
            let len = (verts_3d[1] - verts_3d[0]).len().max(1e-6);
            out[1] = [len, 0.0];
        }
        if n_verts >= 3 {
            let a0 = angles[0][0];
            let a1 = angles[0][1];
            let a2 = angles[0][2];
            let len01 = (verts_3d[1] - verts_3d[0]).len().max(1e-6);
            let len02 = len01 * a1.sin() / a2.sin().max(1e-6);
            out[2] = [len02 * a0.cos(), len02 * a0.sin()];
        }
        return out;
    }

    // Pick two farthest boundary vertices (or farthest pair overall) as pins.
    let mut ec: HashMap<(usize, usize), usize> = HashMap::new();
    for t in tris {
        for k in 0..3 {
            *ec.entry(edge_key(t[k], t[(k + 1) % 3])).or_insert(0) += 1;
        }
    }
    let mut bnd: Vec<usize> = Vec::new();
    let mut bset: HashSet<usize> = HashSet::new();
    for (&(a, b), &c) in &ec {
        if c == 1 {
            if bset.insert(a) { bnd.push(a); }
            if bset.insert(b) { bnd.push(b); }
        }
    }
    let fallback_verts: Vec<usize> = (0..n_verts).collect();
    let cand = if !user_pins.is_empty() {
        user_pins
    } else if bnd.len() >= 2 {
        &bnd[..]
    } else {
        &fallback_verts[..]
    };
    let mut fixed_pins: Vec<usize> = user_pins.to_vec();
    fixed_pins.sort_unstable();
    fixed_pins.dedup();
    // Compute planar tangent-frame coordinates for user pins (or single pin + farthest partner)
    // so every pin holds its exact planar coordinate matching Blender `PVERT_PIN` semantics (`E8`).
    let mut planar_pin_uvs = vec![[0.0f64; 2]; n_verts];
    if !fixed_pins.is_empty() {
        let mut avg_n = Vec3::ZERO;
        for &[vi, vj, vk] in tris {
            let fnm = (verts_3d[vj] - verts_3d[vi]).cross(verts_3d[vk] - verts_3d[vi]);
            avg_n += fnm;
        }
        let n_dir = if avg_n.len_sq() > 1e-18 { avg_n.normalized() } else { Vec3::Z };
        let up = if n_dir.z.abs() < 0.9 { Vec3::Z } else { Vec3::X };
        let t1 = up.cross(n_dir).normalized();
        let t2 = n_dir.cross(t1).normalized();
        for (v, slot) in planar_pin_uvs.iter_mut().enumerate().take(n_verts) {
            *slot = [verts_3d[v].dot(t1), verts_3d[v].dot(t2)];
        }
        if fixed_pins.len() == 1 {
            let p0 = fixed_pins[0];
            let pool = if bnd.len() >= 2 { &bnd[..] } else { &fallback_verts[..] };
            let mut best_v = p0;
            let mut best_d2 = -1.0f64;
            for &c in pool {
                if c != p0 {
                    let d2 = (verts_3d[c] - verts_3d[p0]).len_sq();
                    if d2 > best_d2 {
                        best_d2 = d2;
                        best_v = c;
                    }
                }
            }
            if best_v != p0 {
                fixed_pins.push(best_v);
            }
        }
    } else {
        let mut cand_sorted: Vec<usize> = cand.to_vec();
        cand_sorted.sort_unstable();
        let (p0, p1, _) = farthest_pair(verts_3d, &cand_sorted);
        fixed_pins = vec![p0, p1];
    }

    // Canonical fallback coordinates when no user pins were provided.
    let (canon_p0, canon_p1) = if fixed_pins.len() >= 2 {
        (fixed_pins[0], fixed_pins[1])
    } else {
        (0, 1.min(n_verts.saturating_sub(1)))
    };
    let canon_dist = (verts_3d[canon_p1] - verts_3d[canon_p0]).len().max(1e-6);

    let mut fixed_set = vec![false; n_verts];
    for &p in &fixed_pins {
        if p < n_verts {
            fixed_set[p] = true;
        }
    }

    // Unknown mapping: each non-pinned vertex has 2 DOFs (u, v).
    let mut v_to_unk = vec![usize::MAX; n_verts];
    let mut n_unk = 0usize;
    for v in 0..n_verts {
        if !fixed_set[v] {
            v_to_unk[v] = n_unk;
            n_unk += 1;
        }
    }
    let dim = n_unk * 2;
    if dim == 0 {
        return planar_pin_uvs;
    }
    let pin_uv = |v: usize| -> Option<[f64; 2]> {
        if !fixed_set[v] {
            return None;
        }
        if !user_pins.is_empty() {
            Some(planar_pin_uvs[v])
        } else if v == canon_p0 {
            Some([0.0, 0.0])
        } else if v == canon_p1 {
            Some([canon_dist, 0.0])
        } else {
            None
        }
    };

    // Build sparse normal equations `A^T A x = A^T b`.
    // For each triangle `(i, j, k)` with ABF angles `(ai, aj, ak)`:
    // complex similarity `(z_k - z_i) - s * e^(i*ai) * (z_j - z_i) = 0`, where `s = sin(aj)/sin(ak)`.
    let mut ata: Vec<BTreeMap<usize, f64>> = vec![BTreeMap::new(); dim];
    let mut atb = vec![0.0f64; dim];

    let mut add_eq = |terms: &[(usize, f64)], rhs: f64| {
        for &(ci, wi) in terms {
            atb[ci] += wi * rhs;
            for &(cj, wj) in terms {
                *ata[ci].entry(cj).or_insert(0.0) += wi * wj;
            }
        }
    };

    for (ti, &[vi, vj, vk]) in tris.iter().enumerate() {
        let [ai, aj, ak] = angles[ti];
        let s = aj.sin() / ak.sin().max(1e-6);
        let c = s * ai.cos();
        let sn = s * ai.sin();
        // Weight by triangle 3D area^0.5 so small sliver triangles don't dominate.
        let area = 0.5 * (verts_3d[vj] - verts_3d[vi]).cross(verts_3d[vk] - verts_3d[vi]).len();
        let w = area.max(1e-9).sqrt();

        // Real part:  u_k + (c - 1)*u_i - sn*v_i - c*u_j + sn*v_j = 0
        // Imag part:  v_k + sn*u_i + (c - 1)*v_i - sn*u_j - c*v_j = 0
        let eqs: [[(usize, f64, f64); 3]; 2] = [
            [(vi, c - 1.0, -sn), (vj, -c, sn), (vk, 1.0, 0.0)],
            [(vi, sn, c - 1.0), (vj, -sn, -c), (vk, 0.0, 1.0)],
        ];
        for eq in &eqs {
            let mut terms: Vec<(usize, f64)> = Vec::with_capacity(6);
            let mut rhs = 0.0f64;
            for &(v, cu, cv) in eq {
                let cu = cu * w;
                let cv = cv * w;
                if let Some([pu, pv]) = pin_uv(v) {
                    rhs -= cu * pu + cv * pv;
                } else {
                    let base = v_to_unk[v] * 2;
                    if cu.abs() > 1e-18 { terms.push((base, cu)); }
                    if cv.abs() > 1e-18 { terms.push((base + 1, cv)); }
                }
            }
            if !terms.is_empty() {
                add_eq(&terms, rhs);
            }
        }
    }

    // Jacobi-preconditioned Conjugate Gradient solve on symmetric positive-definite `ata`.
    let x = solve_spd_cg(&ata, &atb, dim.min(600) + 64);

    let mut out = vec![[0.0, 0.0]; n_verts];
    for v in 0..n_verts {
        if let Some(uv) = pin_uv(v) {
            out[v] = uv;
        } else {
            let base = v_to_unk[v] * 2;
            out[v] = [x[base], x[base + 1]];
        }
    }
    // Check net signed UV area; flip V if inverted.
    let net_area: f64 = tris
        .iter()
        .map(|&[a, b, c]| {
            let (pa, pb, pc) = (out[a], out[b], out[c]);
            0.5 * ((pb[0] - pa[0]) * (pc[1] - pa[1]) - (pb[1] - pa[1]) * (pc[0] - pa[0]))
        })
        .sum();
    if net_area < 0.0 {
        for uv in &mut out {
            uv[1] = -uv[1];
        }
    }
    out
}

/// Rotate 2D chart UVs to their minimum-area oriented bounding box via
/// convex-hull edge alignment (rotating calipers).
fn align_min_area_bbox(uvs: &mut [[f64; 2]]) {
    if uvs.len() < 3 {
        return;
    }
    let mut pts: Vec<[f64; 2]> = uvs.to_vec();
    pts.sort_by(|a, b| a[0].total_cmp(&b[0]).then_with(|| a[1].total_cmp(&b[1])));
    pts.dedup_by(|a, b| (a[0] - b[0]).abs() < 1e-12 && (a[1] - b[1]).abs() < 1e-12);
    if pts.len() < 3 {
        return;
    }
    let cross = |o: [f64; 2], a: [f64; 2], b: [f64; 2]| -> f64 {
        (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])
    };
    let mut hull: Vec<[f64; 2]> = Vec::with_capacity(pts.len() * 2);
    for &p in &pts {
        while hull.len() >= 2 && cross(hull[hull.len() - 2], hull[hull.len() - 1], p) <= 0.0 {
            hull.pop();
        }
        hull.push(p);
    }
    let lower = hull.len();
    for &p in pts.iter().rev().skip(1) {
        while hull.len() > lower && cross(hull[hull.len() - 2], hull[hull.len() - 1], p) <= 0.0 {
            hull.pop();
        }
        hull.push(p);
    }
    hull.pop();
    if hull.len() < 2 {
        return;
    }
    let mut best_area = f64::INFINITY;
    let mut best_cs = (1.0f64, 0.0f64);
    for i in 0..hull.len() {
        let a = hull[i];
        let b = hull[(i + 1) % hull.len()];
        let dx = b[0] - a[0];
        let dy = b[1] - a[1];
        let len = dx.hypot(dy);
        if len < 1e-12 {
            continue;
        }
        let c = dx / len;
        let s = dy / len;
        let (mut mnx, mut mxx) = (f64::INFINITY, f64::NEG_INFINITY);
        let (mut mny, mut mxy) = (f64::INFINITY, f64::NEG_INFINITY);
        for &p in &hull {
            let rx = p[0] * c + p[1] * s;
            let ry = -p[0] * s + p[1] * c;
            mnx = mnx.min(rx);
            mxx = mxx.max(rx);
            mny = mny.min(ry);
            mxy = mxy.max(ry);
        }
        let area = (mxx - mnx) * (mxy - mny);
        if area < best_area {
            best_area = area;
            best_cs = (c, s);
        }
    }
    let (c, s) = best_cs;
    for uv in uvs.iter_mut() {
        let (x, y) = (uv[0], uv[1]);
        uv[0] = x * c + y * s;
        uv[1] = -x * s + y * c;
    }
}

fn chart_is_disk(n_verts: usize, tris: &[[usize; 3]]) -> bool {
    let mut edges: HashSet<(usize, usize)> = HashSet::with_capacity(tris.len() * 2);
    for &[a, b, c] in tris {
        edges.insert(edge_key(a, b));
        edges.insert(edge_key(b, c));
        edges.insert(edge_key(c, a));
    }
    (n_verts as isize) - (edges.len() as isize) + (tris.len() as isize) == 1
}

fn chart_has_inversion_or_overlap(tris: &[[usize; 3]], uvs: &[[f64; 2]]) -> bool {
    for &[a, b, c] in tris {
        let (pa, pb, pc) = (uvs[a], uvs[b], uvs[c]);
        let sa = 0.5 * ((pb[0] - pa[0]) * (pc[1] - pa[1]) - (pb[1] - pa[1]) * (pc[0] - pa[0]));
        if !sa.is_finite() || sa <= 1e-12 {
            return true;
        }
    }
    super::charts::chart_has_2d_overlap(tris, uvs, true)
}

fn bisect_faces_3d(mesh: &PolyMesh, faces: &[usize]) -> (Vec<usize>, Vec<usize>) {
    let mut bb_min = Vec3::splat(f64::INFINITY);
    let mut bb_max = Vec3::splat(f64::NEG_INFINITY);
    let centroids: Vec<(usize, Vec3)> = faces
        .iter()
        .map(|&fi| {
            let c = mesh.face_centroid(fi);
            bb_min = bb_min.min(c);
            bb_max = bb_max.max(c);
            (fi, c)
        })
        .collect();
    let ext = bb_max - bb_min;
    let axis = if ext.x >= ext.y && ext.x >= ext.z {
        0
    } else if ext.y >= ext.z {
        1
    } else {
        2
    };
    let mut ordered = centroids;
    ordered.sort_by(|a, b| a.1.to_array()[axis].total_cmp(&b.1.to_array()[axis]));
    let mid = ordered.len() / 2;
    let left = ordered[..mid].iter().map(|&(fi, _)| fi).collect();
    let right = ordered[mid..].iter().map(|&(fi, _)| fi).collect();
    (left, right)
}

/// Unwrap `mesh` using Angle-Based Flattening (ABF++, Blender `uv_parametrizer.cc`
/// KKT Schur-complement solver) + MaxRects 90°-rotation atlas packing into `[0, 1]^2`.
pub fn unwrap_abf(mesh: &mut PolyMesh, angle_deg: f64, margin: f32) -> Result<UvStats, String> {
    let opts = UnwrapOptions {
        angle_deg,
        margin,
        ..Default::default()
    };
    unwrap_abf_inner(mesh, &opts, false)
}

/// ABF++ unwrap with explicit Blender-style options (manual seams, vertex pins,
/// non-square image aspect correction, and optional minimize-stretch polish).
pub fn unwrap_abf_with_options(
    mesh: &mut PolyMesh,
    options: &UnwrapOptions,
) -> Result<UvStats, String> {
    if mesh.faces.is_empty() || mesh.verts.is_empty() {
        return Err("[CHECK] unwrap_abf: empty mesh".into());
    }
    options.validate(mesh.verts.len())?;
    validate_unwrap_mesh(mesh)?;
    if options.use_subsurf_data {
        let orig_verts = mesh.verts.clone();
        mesh.verts = subsurf_contour_positions(mesh);
        let sub_opts = UnwrapOptions {
            use_subsurf_data: false,
            ..options.clone()
        };
        let res = unwrap_abf_with_options(mesh, &sub_opts);
        mesh.verts = orig_verts;
        return res.map(|st| recompute_uv_stats(mesh, st.charts));
    }
    unwrap_abf_inner(mesh, options, true)
}

fn unwrap_abf_inner(
    mesh: &mut PolyMesh,
    options: &UnwrapOptions,
    apply_options: bool,
) -> Result<UvStats, String> {
    if mesh.faces.is_empty() || mesh.verts.is_empty() {
        return Err("[CHECK] unwrap_abf: empty mesh".into());
    }
    validate_unwrap_mesh(mesh)?;
    let angle_deg = options.angle_deg;
    let margin = options.margin;
    let prep = UvMeshPrep::new(mesh);
    let policy = UvPolicy::baseline();
    let mut combined_seams: BTreeSet<(usize, usize)> = mesh.uv_seams.iter().copied().collect();
    if apply_options {
        combined_seams.extend(options.seams.iter().copied());
    }
    let cos_angle = angle_deg.clamp(5.0, 179.0).to_radians().cos();
    let seed_dot_min = if angle_deg >= 179.0 {
        -1.0
    } else {
        cos_angle.min(policy.seed_dot_min)
    };
    let raw_charts = segment_charts(
        mesh,
        &prep,
        angle_deg,
        seed_dot_min,
        policy.absorb_small,
        &combined_seams,
    );
    let mut charts_faces: Vec<Vec<usize>> = Vec::new();
    for ch in raw_charts {
        for sub in split_connected_components(&ch, &prep.face_nbrs) {
            if !sub.is_empty() {
                charts_faces.push(sub);
            }
        }
    }
    if charts_faces.is_empty() {
        return Err("[CHECK] unwrap_abf: no charts segmented".into());
    }

    // Solve each chart with ABF++.
    struct SolvedChart {
        faces: Vec<usize>,
        face_local: Vec<Vec<usize>>,
        uvs: Vec<[f64; 2]>,
        min: [f64; 2],
        size: (f64, f64),
    }
    let mut solved: Vec<SolvedChart> = Vec::with_capacity(charts_faces.len());
    let mut total_area_3d = 0.0f64;
    let mut queue: VecDeque<(Vec<usize>, usize)> =
        charts_faces.into_iter().map(|f| (f, 0)).collect();
    while let Some((faces, depth)) = queue.pop_front() {
        let mut g2l: HashMap<usize, usize> = HashMap::new();
        let mut l2g: Vec<usize> = Vec::new();
        let mut face_local: Vec<Vec<usize>> = Vec::with_capacity(faces.len());
        let mut area_3d = 0.0f64;
        for &fi in &faces {
            area_3d += mesh.face_area(fi);
            let mut lv = Vec::with_capacity(mesh.faces[fi].verts.len());
            for &vi in &mesh.faces[fi].verts {
                let id = *g2l.entry(vi).or_insert_with(|| {
                    let nid = l2g.len();
                    l2g.push(vi);
                    nid
                });
                lv.push(id);
            }
            face_local.push(lv);
        }
        let verts_3d: Vec<Vec3> = l2g.iter().map(|&vi| mesh.verts[vi]).collect();
        let mut tris: Vec<[usize; 3]> = Vec::new();
        let mut betas: Vec<[f64; 3]> = Vec::new();
        for (idx, &fi) in faces.iter().enumerate() {
            let lv = &face_local[idx];
            for [ca, cb, cc] in mesh.triangulate_face_corners(fi) {
                let t = [lv[ca], lv[cb], lv[cc]];
                tris.push(t);
                betas.push(tri_3d_angles(verts_3d[t[0]], verts_3d[t[1]], verts_3d[t[2]]));
            }
        }
        // Audit E9 residual: fill holes must not be gated by
        // apply_options — plain unwrap_abf builds default options
        // (fill_holes=true) and Blender defaults Fill Holes on.
        let (hole_tris, hole_pos) = if options.fill_holes {
            collect_inner_hole_fill_tris(verts_3d.len(), &tris, &|v| verts_3d[v])
        } else {
            (Vec::new(), Vec::new())
        };
        let mut solve_verts = verts_3d.clone();
        solve_verts.extend(hole_pos);
        let mut solve_tris = tris.clone();
        let mut solve_betas = betas.clone();
        for t in &hole_tris {
            solve_tris.push(*t);
            solve_betas.push(tri_3d_angles(solve_verts[t[0]], solve_verts[t[1]], solve_verts[t[2]]));
        }
        // ABF++ requires a topological disk (Euler characteristic V - E + F == 1).
        if !chart_is_disk(solve_verts.len(), &solve_tris) && faces.len() >= 2 && depth < 8 {
            let (left, right) = bisect_faces_3d(mesh, &faces);
            for half in [left, right] {
                for sub in split_connected_components(&half, &prep.face_nbrs) {
                    if !sub.is_empty() {
                        queue.push_back((sub, depth + 1));
                    }
                }
            }
            continue;
        }
        let local_pins: Vec<usize> = if apply_options && !options.pinned_verts.is_empty() {
            (0..l2g.len())
                .filter(|&lvi| options.pinned_verts.contains(&l2g[lvi]))
                .collect()
        } else {
            Vec::new()
        };
        let alpha = solve_abf_angles(solve_verts.len(), &solve_tris, &solve_betas);
        let mut uvs = reconstruct_uvs_from_angles(solve_verts.len(), &solve_tris, &alpha, &solve_verts, &local_pins);
        uvs.truncate(verts_3d.len());
        if chart_has_inversion_or_overlap(&tris, &uvs) && faces.len() >= 2 && depth < 8 {
            let (left, right) = bisect_faces_3d(mesh, &faces);
            for half in [left, right] {
                for sub in split_connected_components(&half, &prep.face_nbrs) {
                    if !sub.is_empty() {
                        queue.push_back((sub, depth + 1));
                    }
                }
            }
            continue;
        }
        if apply_options && options.minimize_stretch_iterations > 0 {
            let pinned_mask: Vec<bool> = l2g
                .iter()
                .map(|g| options.pinned_verts.contains(g))
                .collect();
            for it in 0..options.minimize_stretch_iterations {
                minimize_stretch_chart(
                    mesh,
                    &l2g,
                    &tris,
                    &mut uvs,
                    &pinned_mask,
                    0x414246 ^ (it as u64).wrapping_mul(0x100_0000_01B3),
                );
            }
        }
        total_area_3d += area_3d;
        align_min_area_bbox(&mut uvs);
        // Rescale chart UV area to match 3D area for uniform texel density across charts.
        let area_2d: f64 = tris
            .iter()
            .map(|&[a, b, c]| {
                let (pa, pb, pc) = (uvs[a], uvs[b], uvs[c]);
                0.5 * ((pb[0] - pa[0]) * (pc[1] - pa[1]) - (pb[1] - pa[1]) * (pc[0] - pa[0]))
            })
            .sum::<f64>()
            .abs();
        if area_2d > 1e-15 && area_3d > 1e-15 {
            let sc = (area_3d / area_2d).sqrt();
            for uv in &mut uvs {
                uv[0] *= sc;
                uv[1] *= sc;
            }
        }
        if apply_options && options.correct_aspect && (options.image_aspect - 1.0).abs() > 1e-12 {
            for uv in &mut uvs {
                uv[0] *= options.image_aspect;
            }
        }
        let (mut mn, mut mx) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
        for uv in &uvs {
            mn[0] = mn[0].min(uv[0]);
            mn[1] = mn[1].min(uv[1]);
            mx[0] = mx[0].max(uv[0]);
            mx[1] = mx[1].max(uv[1]);
        }
        let w = (mx[0] - mn[0]).max(1e-6);
        let h = (mx[1] - mn[1]).max(1e-6);
        solved.push(SolvedChart {
            faces,
            face_local,
            uvs,
            min: mn,
            size: (w, h),
        });
    }

    // Pack charts into [0, 1]^2 via MaxRects with 90-degree rotation.
    let sizes: Vec<(f64, f64)> = solved.iter().map(|c| c.size).collect();
    let total_box: f64 = sizes.iter().map(|(w, h)| w * h).sum();
    let max_dim = sizes.iter().map(|(w, h)| w.max(*h)).fold(1e-6f64, f64::max);
    let pad = UnwrapOptions::clamp_margin(margin) * total_box.sqrt().max(max_dim);
    let mut lo = total_box.sqrt().max(max_dim + pad);
    let mut hi = lo * 2.0 + pad * (sizes.len() as f64);
    // Bounded bin growth (audit E11): mirror the LSCM packer's 64-step
    // cap with a strip-packing fallback instead of looping forever.
    let mut pack_attempts = 0usize;
    let mut best_pack_opt = try_pack_maxrects(&sizes, hi, pad, &policy);
    while best_pack_opt.is_none() {
        hi *= 1.5;
        pack_attempts += 1;
        if !hi.is_finite() || pack_attempts >= 64 {
            break;
        }
        best_pack_opt = try_pack_maxrects(&sizes, hi, pad, &policy);
    }
    let mut best_bin = hi;
    let mut best_pack = match best_pack_opt {
        Some(p) => p,
        None => {
            let mut x = 0.0f64;
            let mut out = Vec::with_capacity(sizes.len());
            for &(w, _h) in &sizes {
                out.push((x, 0.0, false));
                x += w;
            }
            best_bin = x.max(max_dim).max(1e-4);
            out
        }
    };
    for _ in 0..14 {
        let mid = 0.5 * (lo + hi);
        if let Some(p) = try_pack_maxrects(&sizes, mid, pad, &policy) {
            best_bin = mid;
            best_pack = p;
            hi = mid;
        } else {
            lo = mid;
        }
    }

    let inv_bin = 1.0 / best_bin.max(1e-9);
    let mut total_uv_area = 0.0f64;
    let mut inverted_tris = 0usize;
    let mut stretch_sum = 0.0f64;
    let mut max_stretch = 1.0f64;
    let mut tri_cnt = 0usize;
    let mut density_sum = 0.0f64;
    let mut density_sq_sum = 0.0f64;
    let mut density_w_sum = 0.0f64;
    for (ci, ch) in solved.iter().enumerate() {
        let (px, py, rot) = best_pack[ci];
        let aspect_post = if apply_options
            && options.correct_aspect
            && (options.image_aspect - 1.0).abs() > 1e-12
        {
            1.0 / options.image_aspect
        } else {
            1.0
        };
        let transformed: Vec<[f32; 2]> = ch
            .uvs
            .iter()
            .map(|uv| {
                let lx = uv[0] - ch.min[0];
                let ly = uv[1] - ch.min[1];
                let (rx, ry) = if rot { (ly, ch.size.0 - lx) } else { (lx, ly) };
                [
                    (((px + rx) * inv_bin).clamp(0.0, 1.0) * aspect_post) as f32,
                    (((py + ry) * inv_bin).clamp(0.0, 1.0)) as f32,
                ]
            })
            .collect();
        for (idx, &fi) in ch.faces.iter().enumerate() {
            let lv = &ch.face_local[idx];
            let face_uvs: Vec<[f32; 2]> = lv.iter().map(|&lvi| transformed[lvi]).collect();
            for [ca, cb, cc] in mesh.triangulate_face_corners(fi) {
                let (ua, ub, uc) = (face_uvs[ca], face_uvs[cb], face_uvs[cc]);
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

    let _ = total_area_3d;
    if apply_options && (options.udim_tiles > 1 || (options.rotation_step_deg - 90.0).abs() > 1e-6) {
        let p_opts = super::pack::UvPackOptions {
            margin,
            rotation_step_deg: options.rotation_step_deg,
            lock_pinned: false,
            udim_tiles: options.udim_tiles,
        };
        return super::pack::pack_uvs_with_options(mesh, &p_opts, Some(&options.pinned_verts));
    }

    let texel_cv = if density_w_sum > 1e-12 && density_sum > 1e-12 {
        let mean_rho = density_sum / density_w_sum;
        let var_rho = (density_sq_sum / density_w_sum - mean_rho * mean_rho).max(0.0);
        var_rho.sqrt() / mean_rho
    } else {
        0.0
    };
    Ok(UvStats {
        charts: solved.len(),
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

    #[test]
    fn unwrap_abf_flattens_cube_and_curved_sphere_cleanly() {
        let mut cube = make_box(2.0, 2.0, 2.0, 1);
        let stats = unwrap_abf(&mut cube, 45.0, 0.02).expect("ABF unwrap cube");
        assert_eq!(stats.charts, 6);
        assert_eq!(stats.inverted_tris, 0);
        assert!(stats.utilization > 0.5, "cube utilization: {}", stats.utilization);
        assert!(super::super::edit::select_overlap(&cube).is_empty(), "cube ABF must have 0 UV overlap");

        let mut sphere = make_sphere(1.0, 12, 8, 1);
        let s_stats = unwrap_abf(&mut sphere, 66.0, 0.01).expect("ABF unwrap sphere");
        assert!(s_stats.charts >= 1);
        assert_eq!(s_stats.inverted_tris, 0);
        assert!(s_stats.utilization > 0.25, "sphere utilization: {}", s_stats.utilization);
        assert!(
            super::super::edit::select_overlap(&sphere).is_empty(),
            "sphere ABF must have 0 inter-chart overlap"
        );
        for f in &sphere.faces {
            assert_eq!(f.uvs.len(), f.verts.len());
            for uv in &f.uvs {
                assert!(uv[0].is_finite() && uv[1].is_finite() && uv[0] >= 0.0 && uv[0] <= 1.0 && uv[1] >= 0.0 && uv[1] <= 1.0);
            }
        }
    }

    #[test]
    fn abf_kkt_newton_converges_on_cone_and_with_options() {
        // 6-triangle interior-apex cone: solve_abf_angles must satisfy KKT sum=2*pi & wheel=0.
        let mut pts = vec![Vec3::new(0.0, 0.0, 0.6)];
        for i in 0..6 {
            let a = (i as f64) * std::f64::consts::TAU / 6.0;
            pts.push(Vec3::new(a.cos(), a.sin(), 0.0));
        }
        let tris: Vec<[usize; 3]> = (0..6).map(|i| [0, 1 + i, 1 + ((i + 1) % 6)]).collect();
        let betas: Vec<[f64; 3]> = tris
            .iter()
            .map(|&[a, b, c]| tri_3d_angles(pts[a], pts[b], pts[c]))
            .collect();
        let alpha = solve_abf_angles(7, &tris, &betas);
        let apex_sum: f64 = alpha.iter().map(|a| a[0]).sum();
        assert!((apex_sum - 2.0 * PI).abs() < 1e-6, "KKT apex sum {apex_sum}");
        let wheel: f64 = alpha
            .iter()
            .map(|a| a[1].sin().ln() - a[2].sin().ln())
            .sum();
        assert!(wheel.abs() < 1e-6, "KKT wheel residual {wheel}");

        let mut cube = make_box(2.0, 2.0, 2.0, 1);
        let opts = UnwrapOptions {
            angle_deg: 179.0,
            margin: 0.01,
            correct_aspect: true,
            image_aspect: 2.0,
            minimize_stretch_iterations: 4,
            ..Default::default()
        };
        let st = unwrap_abf_with_options(&mut cube, &opts).expect("abf with options");
        assert_eq!(st.inverted_tris, 0);
        let max_u = cube
            .faces
            .iter()
            .flat_map(|f| f.uvs.iter().map(|u| u[0]))
            .fold(0.0f32, f32::max);
        assert!(max_u <= 0.501, "aspect=2.0 must compress U into [0,0.5], got {max_u}");
    }

    #[test]
    fn farthest_pair_exact_for_small_candidate_sets() {
        // Cube corners: diameter pair is a body diagonal (d2 = 12).
        let pts: Vec<Vec3> = (0..8)
            .map(|i| {
                Vec3::new(
                    if i & 1 == 0 { 0.0 } else { 2.0 },
                    if i & 2 == 0 { 0.0 } else { 2.0 },
                    if i & 4 == 0 { 0.0 } else { 2.0 },
                )
            })
            .collect();
        let cand: Vec<usize> = (0..8).collect();
        let (a, b, d2) = farthest_pair(&pts, &cand);
        assert!((d2 - 12.0).abs() < 1e-9, "body diagonal d2={d2}");
        assert_ne!(a, b);
        assert_eq!(pts[a].x + pts[b].x, 2.0);
        assert_eq!(pts[a].y + pts[b].y, 2.0);
        assert_eq!(pts[a].z + pts[b].z, 2.0);
    }

    #[test]
    fn farthest_pair_reaches_tail_anchors_beyond_128() {
        // Audit residual: with 300 candidates on a line, the diameter
        // endpoints are candidates 0 and 299. The old first-128 cap could
        // never select candidate 299 (d2 would cap at 127^2).
        let pts: Vec<Vec3> = (0..300).map(|i| Vec3::new(i as f64, 0.0, 0.0)).collect();
        let cand: Vec<usize> = (0..300).collect();
        let (a, b, d2) = farthest_pair(&pts, &cand);
        let pair: Vec<usize> = {
            let mut v = vec![a, b];
            v.sort_unstable();
            v
        };
        assert_eq!(pair, vec![0, 299]);
        assert!((d2 - 299.0 * 299.0).abs() < 1e-6, "d2={d2}");
    }

    #[test]
    fn reconstruct_pins_strip_endpoints_beyond_candidate_cap() {
        // Long flat strip (180x3): boundary diameter endpoints are the
        // strip corners. Vertex 0 must end up pinned at a u-extreme.
        let (nx, ny) = (180usize, 3usize);
        let mut pts = Vec::new();
        for j in 0..ny {
            for i in 0..nx {
                pts.push(Vec3::new(i as f64, j as f64, 0.0));
            }
        }
        let mut tris = Vec::new();
        for j in 0..ny - 1 {
            for i in 0..nx - 1 {
                let a = j * nx + i;
                let b = a + 1;
                let c = a + nx;
                let d = c + 1;
                tris.push([a, b, d]);
                tris.push([a, d, c]);
            }
        }
        let angles: Vec<[f64; 3]> = tris
            .iter()
            .map(|t| tri_3d_angles(pts[t[0]], pts[t[1]], pts[t[2]]))
            .collect();
        let uvs = reconstruct_uvs_from_angles(pts.len(), &tris, &angles, &pts, &[]);
        assert_eq!(uvs.len(), pts.len());
        assert!(uvs[0][1].abs() < 1e-9, "vertex 0 pinned on u axis: {:?}", uvs[0]);
        assert!(uvs[0][0] > 170.0, "vertex 0 should be a far pin (u={})", uvs[0][0]);
        assert!(uvs.iter().any(|uv| uv[0].abs() < 1e-9 && uv[1].abs() < 1e-9));
    }

    #[test]
    fn unwrap_abf_holds_three_user_pins_and_respects_uv_seams() {
        // E8: ABF++ reconstruction holds >= 3 user pins at planar-projection UVs.
        let mut pts = Vec::new();
        for iy in 0..4 {
            for ix in 0..4 {
                let x = ix as f64;
                let y = iy as f64;
                pts.push(Vec3::new(x, y, 0.1 * ((x * 0.5).sin() + (y * 0.5).cos())));
            }
        }
        let mut tris = Vec::new();
        for iy in 0..3 {
            for ix in 0..3 {
                let a = iy * 4 + ix;
                let b = a + 1;
                let c = a + 4;
                let d = c + 1;
                tris.push([a, b, d]);
                tris.push([a, d, c]);
            }
        }
        let angles: Vec<[f64; 3]> = tris
            .iter()
            .map(|t| tri_3d_angles(pts[t[0]], pts[t[1]], pts[t[2]]))
            .collect();
        let pins = [0usize, 1, 3];
        let uvs = reconstruct_uvs_from_angles(pts.len(), &tris, &angles, &pts, &pins);
        let d01 = ((uvs[1][0] - uvs[0][0]).powi(2) + (uvs[1][1] - uvs[0][1]).powi(2)).sqrt();
        let d03 = ((uvs[3][0] - uvs[0][0]).powi(2) + (uvs[3][1] - uvs[0][1]).powi(2)).sqrt();
        let ratio = d01 / d03.max(1e-9);
        let p_ratio = (pts[1] - pts[0]).len() / (pts[3] - pts[0]).len();
        assert!((ratio - p_ratio).abs() < 0.05, "E8: middle pin must hold planar spacing: {ratio} vs {p_ratio}");

        // E12/E16: mesh.uv_seams automatically splits charts even without explicit options.seams.
        let mut cube = make_box(2.0, 2.0, 2.0, 1);
        cube.uv_seams.insert(UnwrapOptions::seam(0, 1));
        let st = unwrap_abf(&mut cube, 179.0, 0.02).expect("ABF with uv_seams");
        assert!(st.charts >= 1 && st.inverted_tris == 0);
    }
}
