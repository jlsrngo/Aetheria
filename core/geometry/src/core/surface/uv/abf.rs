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

use super::charts::{segment_charts, split_connected_components};
use super::pack::try_pack_maxrects;
use super::types::{UvMeshPrep, UvStats};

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

/// Optimize 2D triangle angles for one chart via iterative projection onto the
/// triangle-sum, interior-vertex-sum, and wheel log-sin manifolds (ABF++).
fn solve_abf_angles(
    n_verts: usize,
    tris: &[[usize; 3]],
    beta_in: &[[f64; 3]],
) -> Vec<[f64; 3]> {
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
    let interior_verts: Vec<usize> = (0..n_verts)
        .filter(|&v| !is_boundary[v] && vert_corners[v].len() >= 3)
        .collect();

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
    // Inverse-squared target weights `w = 1 / beta^2` (clamped for conditioning).
    let weights: Vec<[f64; 3]> = beta
        .iter()
        .map(|b| {
            [
                1.0 / (b[0].max(0.05) * b[0].max(0.05)),
                1.0 / (b[1].max(0.05) * b[1].max(0.05)),
                1.0 / (b[2].max(0.05) * b[2].max(0.05)),
            ]
        })
        .collect();

    let mut alpha = beta.clone();
    // Alternating weighted projections onto the 3 ABF constraint families (fast convergence).
    for _iter in 0..40 {
        // 1. Soft pull toward target beta_star (weighted gradient step).
        for ti in 0..nt {
            for k in 0..3 {
                alpha[ti][k] += 0.15 * (beta[ti][k] - alpha[ti][k]);
            }
        }
        // 2. Project each triangle onto sum(alpha) = pi with inverse weights 1/w.
        for ti in 0..nt {
            let res = PI - (alpha[ti][0] + alpha[ti][1] + alpha[ti][2]);
            let inv_w = [1.0 / weights[ti][0], 1.0 / weights[ti][1], 1.0 / weights[ti][2]];
            let denom = inv_w[0] + inv_w[1] + inv_w[2];
            if denom > 1e-18 {
                let lam = res / denom;
                for k in 0..3 {
                    alpha[ti][k] = (alpha[ti][k] + lam * inv_w[k]).clamp(MIN_ANGLE, MAX_ANGLE);
                }
            }
        }
        // 3. Project each interior vertex onto sum(alpha_v) = 2*pi.
        for &v in &interior_verts {
            let sum: f64 = vert_corners[v].iter().map(|&(ti, k)| alpha[ti][k]).sum();
            let res = 2.0 * PI - sum;
            let denom: f64 = vert_corners[v].iter().map(|&(ti, k)| 1.0 / weights[ti][k]).sum();
            if denom > 1e-18 {
                let lam = res / denom;
                for &(ti, k) in &vert_corners[v] {
                    alpha[ti][k] = (alpha[ti][k] + lam / weights[ti][k]).clamp(MIN_ANGLE, MAX_ANGLE);
                }
            }
        }
        // 4. Linearized wheel log-sin compatibility projection at each interior vertex:
        //    g(alpha) = sum_{t around v} (ln sin(a_next) - ln sin(a_prev)) = 0
        //    dg/da_next = cot(a_next), dg/da_prev = -cot(a_prev).
        for &v in &interior_verts {
            let mut g = 0.0f64;
            let mut norm2 = 0.0f64;
            for &(ti, k) in &vert_corners[v] {
                let kn = (k + 1) % 3;
                let kp = (k + 2) % 3;
                let an = alpha[ti][kn];
                let ap = alpha[ti][kp];
                g += an.sin().max(1e-9).ln() - ap.sin().max(1e-9).ln();
                let cot_n = an.cos() / an.sin().max(1e-6);
                let cot_p = ap.cos() / ap.sin().max(1e-6);
                norm2 += (cot_n * cot_n) / weights[ti][kn] + (cot_p * cot_p) / weights[ti][kp];
            }
            if norm2 > 1e-12 && g.abs() > 1e-9 {
                let step = (g / norm2).clamp(-0.2, 0.2);
                for &(ti, k) in &vert_corners[v] {
                    let kn = (k + 1) % 3;
                    let kp = (k + 2) % 3;
                    let cot_n = alpha[ti][kn].cos() / alpha[ti][kn].sin().max(1e-6);
                    let cot_p = alpha[ti][kp].cos() / alpha[ti][kp].sin().max(1e-6);
                    alpha[ti][kn] = (alpha[ti][kn] - step * cot_n / weights[ti][kn]).clamp(MIN_ANGLE, MAX_ANGLE);
                    alpha[ti][kp] = (alpha[ti][kp] + step * cot_p / weights[ti][kp]).clamp(MIN_ANGLE, MAX_ANGLE);
                }
            }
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

/// Reconstruct 2D UV coordinates from optimal ABF triangle angles via sparse
/// normal-equation Conjugate Gradient (minimizing `sum_t |M_t * z|^2` with two
/// farthest boundary vertices pinned).
fn reconstruct_uvs_from_angles(
    n_verts: usize,
    tris: &[[usize; 3]],
    angles: &[[f64; 3]],
    verts_3d: &[Vec3],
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
    let cand = if bnd.len() >= 2 { &bnd[..] } else { &(0..n_verts).collect::<Vec<_>>()[..] };
    let (mut p0, mut p1) = (cand[0], cand[1]);
    let mut best_d2 = -1.0f64;
    for i in 0..cand.len().min(128) {
        for j in (i + 1)..cand.len().min(128) {
            let d2 = (verts_3d[cand[i]] - verts_3d[cand[j]]).len_sq();
            if d2 > best_d2 {
                best_d2 = d2;
                p0 = cand[i];
                p1 = cand[j];
            }
        }
    }
    let pin_dist = best_d2.max(1e-12).sqrt();

    // Unknown mapping: each non-pinned vertex has 2 DOFs (u, v).
    let mut v_to_unk = vec![usize::MAX; n_verts];
    let mut n_unk = 0usize;
    for v in 0..n_verts {
        if v != p0 && v != p1 {
            v_to_unk[v] = n_unk;
            n_unk += 1;
        }
    }
    let dim = n_unk * 2;
    let pin_uv = |v: usize| -> Option<[f64; 2]> {
        if v == p0 {
            Some([0.0, 0.0])
        } else if v == p1 {
            Some([pin_dist, 0.0])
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
    let mut x = vec![0.0f64; dim];
    if dim > 0 {
        let diag: Vec<f64> = (0..dim)
            .map(|i| ata[i].get(&i).copied().unwrap_or(1.0).max(1e-12))
            .collect();
        let matvec = |v: &[f64]| -> Vec<f64> {
            (0..dim)
                .map(|i| ata[i].iter().map(|(&j, &a)| a * v[j]).sum())
                .collect()
        };
        let mut r = atb.clone();
        let mut z: Vec<f64> = r.iter().zip(&diag).map(|(ri, di)| ri / di).collect();
        let mut p = z.clone();
        let mut rz: f64 = r.iter().zip(&z).map(|(a, b)| a * b).sum();
        let b_norm2: f64 = atb.iter().map(|v| v * v).sum();
        let tol2 = 1e-18 * b_norm2.max(1.0);
        for _ in 0..(dim.min(600) + 64) {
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
    }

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

fn seg_cross_strict(a: [f64; 2], b: [f64; 2], c: [f64; 2], d: [f64; 2]) -> bool {
    let orient = |p: [f64; 2], q: [f64; 2], r: [f64; 2]| -> f64 {
        (q[0] - p[0]) * (r[1] - p[1]) - (q[1] - p[1]) * (r[0] - p[0])
    };
    let o1 = orient(a, b, c);
    let o2 = orient(a, b, d);
    let o3 = orient(c, d, a);
    let o4 = orient(c, d, b);
    const EPS: f64 = 1e-10;
    ((o1 > EPS && o2 < -EPS) || (o1 < -EPS && o2 > EPS))
        && ((o3 > EPS && o4 < -EPS) || (o3 < -EPS && o4 > EPS))
}

fn pt_in_tri_strict(p: [f64; 2], a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> bool {
    let orient = |u: [f64; 2], v: [f64; 2], w: [f64; 2]| -> f64 {
        (v[0] - u[0]) * (w[1] - u[1]) - (v[1] - u[1]) * (w[0] - u[0])
    };
    let d1 = orient(a, b, p);
    let d2 = orient(b, c, p);
    let d3 = orient(c, a, p);
    const EPS: f64 = 1e-10;
    (d1 > EPS && d2 > EPS && d3 > EPS) || (d1 < -EPS && d2 < -EPS && d3 < -EPS)
}

fn chart_has_inversion_or_overlap(tris: &[[usize; 3]], uvs: &[[f64; 2]]) -> bool {
    let mut bboxes: Vec<[f64; 4]> = Vec::with_capacity(tris.len());
    for &[a, b, c] in tris {
        let (pa, pb, pc) = (uvs[a], uvs[b], uvs[c]);
        let sa = 0.5 * ((pb[0] - pa[0]) * (pc[1] - pa[1]) - (pb[1] - pa[1]) * (pc[0] - pa[0]));
        if !sa.is_finite() || sa <= 1e-12 {
            return true;
        }
        bboxes.push([
            pa[0].min(pb[0]).min(pc[0]),
            pa[1].min(pb[1]).min(pc[1]),
            pa[0].max(pb[0]).max(pc[0]),
            pa[1].max(pb[1]).max(pc[1]),
        ]);
    }
    for i in 0..tris.len() {
        let ti = tris[i];
        let bi = bboxes[i];
        let pi = [uvs[ti[0]], uvs[ti[1]], uvs[ti[2]]];
        for j in (i + 1)..tris.len() {
            let bj = bboxes[j];
            if bi[2] <= bj[0] + 1e-10
                || bj[2] <= bi[0] + 1e-10
                || bi[3] <= bj[1] + 1e-10
                || bj[3] <= bi[1] + 1e-10
            {
                continue;
            }
            let tj = tris[j];
            let pj = [uvs[tj[0]], uvs[tj[1]], uvs[tj[2]]];
            // Check strict edge crossings and interior vertices.
            for ei in 0..3 {
                let (ia, ib) = (pi[ei], pi[(ei + 1) % 3]);
                for ej in 0..3 {
                    let (ja, jb) = (pj[ej], pj[(ej + 1) % 3]);
                    if seg_cross_strict(ia, ib, ja, jb) {
                        return true;
                    }
                }
            }
            for &v in &pi {
                if pt_in_tri_strict(v, pj[0], pj[1], pj[2]) {
                    return true;
                }
            }
            for &v in &pj {
                if pt_in_tri_strict(v, pi[0], pi[1], pi[2]) {
                    return true;
                }
            }
        }
    }
    false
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

/// Unwrap `mesh` using Angle-Based Flattening (ABF++ subset, UV Addendum P1.4)
/// + MaxRects 90°-rotation atlas packing into `[0, 1]^2`.
pub fn unwrap_abf(mesh: &mut PolyMesh, angle_deg: f64, margin: f32) -> Result<UvStats, String> {
    if mesh.faces.is_empty() || mesh.verts.is_empty() {
        return Err("[CHECK] unwrap_abf: empty mesh".into());
    }
    let prep = UvMeshPrep::new(mesh);
    let policy = UvPolicy::baseline();
    let no_seams = BTreeSet::new();
    let seed_dot_min = if angle_deg >= 179.0 {
        -1.0
    } else {
        policy.seed_dot_min
    };
    let raw_charts = segment_charts(
        mesh,
        &prep,
        angle_deg,
        seed_dot_min,
        policy.absorb_small,
        &no_seams,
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
        // ABF++ requires a topological disk (Euler characteristic V - E + F == 1).
        if !chart_is_disk(verts_3d.len(), &tris) && faces.len() >= 2 && depth < 8 {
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
        let alpha = solve_abf_angles(verts_3d.len(), &tris, &betas);
        let mut uvs = reconstruct_uvs_from_angles(verts_3d.len(), &tris, &alpha, &verts_3d);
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
    let pad = (margin.max(0.0) as f64) * total_box.sqrt().max(max_dim);
    let mut lo = total_box.sqrt().max(max_dim + pad);
    let mut hi = lo * 2.0 + pad * (sizes.len() as f64);
    while try_pack_maxrects(&sizes, hi, pad, &policy).is_none() {
        hi *= 1.5;
    }
    let mut best_bin = hi;
    let mut best_pack = try_pack_maxrects(&sizes, hi, pad, &policy).unwrap();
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
        let transformed: Vec<[f32; 2]> = ch
            .uvs
            .iter()
            .map(|uv| {
                let lx = uv[0] - ch.min[0];
                let ly = uv[1] - ch.min[1];
                let (rx, ry) = if rot { (ly, ch.size.0 - lx) } else { (lx, ly) };
                [
                    (((px + rx) * inv_bin).clamp(0.0, 1.0)) as f32,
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
}
