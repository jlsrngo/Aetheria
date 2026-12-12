//! Conformal distortion metrics and fold-safe ARAP relaxation.
use crate::mesh::PolyMesh;

/// Compute `(mean_conformal_stretch, texel_cv)` for a chart's 2D parameterization.
pub(crate) fn chart_uv_distortion(
    mesh: &PolyMesh,
    local_to_global: &[usize],
    tris: &[[usize; 3]],
    uvs: &[[f64; 2]],
) -> (f64, f64) {
    let mut str_sum = 0.0f64;
    let mut tri_cnt = 0usize;
    let mut rho_sum = 0.0f64;
    let mut rho_sq_sum = 0.0f64;
    let mut w_sum = 0.0f64;
    for &[i0, i1, i2] in tris {
        let va = mesh.verts[local_to_global[i0]];
        let vb = mesh.verts[local_to_global[i1]];
        let vc = mesh.verts[local_to_global[i2]];
        let a3 = 0.5 * (vb - va).cross(vc - va).len();
        let ua = uvs[i0];
        let ub = uvs[i1];
        let uc = uvs[i2];
        let a2 =
            0.5 * ((ub[0] - ua[0]) * (uc[1] - ua[1]) - (uc[0] - ua[0]) * (ub[1] - ua[1])).abs();
        if a3 > 1e-12 && a2 > 1e-12 {
            let rho = (a2 / a3).sqrt();
            rho_sum += a3 * rho;
            rho_sq_sum += a3 * rho * rho;
            w_sum += a3;
            let e1_3 = (vb - va).len_sq();
            let e2_3 = (vc - va).len_sq();
            let e3_3 = (vc - vb).len_sq();
            let e1_2 = (ub[0] - ua[0]).powi(2) + (ub[1] - ua[1]).powi(2);
            let e2_2 = (uc[0] - ua[0]).powi(2) + (uc[1] - ua[1]).powi(2);
            let e3_2 = (uc[0] - ub[0]).powi(2) + (uc[1] - ub[1]).powi(2);
            let q3 = (e1_3 + e2_3 + e3_3) / (4.0 * 3.0f64.sqrt() * a3);
            let q2 = (e1_2 + e2_2 + e3_2) / (4.0 * 3.0f64.sqrt() * a2);
            str_sum += (q2 / q3.max(1e-9)).max(q3 / q2.max(1e-9)).clamp(1.0, 20.0);
            tri_cnt += 1;
        }
    }
    let mean_str = if tri_cnt > 0 {
        str_sum / (tri_cnt as f64)
    } else {
        1.0
    };
    let cv = if w_sum > 1e-12 && rho_sum > 1e-12 {
        let m = rho_sum / w_sum;
        (rho_sq_sum / w_sum - m * m).max(0.0).sqrt() / m
    } else {
        0.0
    };
    (mean_str, cv)
}

/// Fold-safe local-global 2D ARAP (As-Rigid-As-Possible) isometric relaxation for curved charts.
/// Pre-normalizes UVs to 3D metric scale, fits optimal 2D rigid rotations `R(theta)` per triangle,
/// applies damped vertex averaging, and rejects any step that flips a triangle's signed area.
pub(crate) fn relax_chart_arap(
    mesh: &PolyMesh,
    local_to_global: &[usize],
    tris: &[[usize; 3]],
    u_pos: &mut [[f64; 2]],
    area_3d: f64,
    iters: usize,
    pinned: &[bool],
) -> bool {
    let nv = u_pos.len();
    if nv < 3 || tris.is_empty() {
        return false;
    }
    let signed_area2 = |a: [f64; 2], b: [f64; 2], c: [f64; 2]| -> f64 {
        (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
    };
    let mut init_area2 = 0.0f64;
    for &[a, b, c] in tris {
        init_area2 += signed_area2(u_pos[a], u_pos[b], u_pos[c]);
    }
    if init_area2.abs() < 1e-12 {
        return false;
    }
    let flip_iso = init_area2 < 0.0;
    // Scale initial UVs to match 3D metric area so ARAP targets start in the right scale
    let init_scale = (area_3d / (0.5 * init_area2.abs())).sqrt();
    if !init_scale.is_finite() || init_scale <= 0.0 {
        return false;
    }
    for p in u_pos.iter_mut() {
        p[0] *= init_scale;
        p[1] *= init_scale;
    }

    let mut iso_tris: Vec<[[f64; 2]; 3]> = Vec::with_capacity(tris.len());
    let mut weights: Vec<f64> = Vec::with_capacity(tris.len());
    for &[i0, i1, i2] in tris {
        let p0 = mesh.verts[local_to_global[i0]];
        let e1 = mesh.verts[local_to_global[i1]] - p0;
        let e2 = mesh.verts[local_to_global[i2]] - p0;
        let l1 = e1.len();
        let a3 = 0.5 * e1.cross(e2).len();
        if l1 < 1e-10 || a3 < 1e-12 {
            iso_tris.push([[0.0, 0.0]; 3]);
            weights.push(0.0);
        } else {
            let x2 = e1.dot(e2) / l1;
            let y2_abs = (2.0 * a3 / l1).max(1e-10);
            let y2 = if flip_iso { -y2_abs } else { y2_abs };
            iso_tris.push([[0.0, 0.0], [l1, 0.0], [x2, y2]]);
            weights.push(a3);
        }
    }

    let mut acc_x = vec![0.0f64; nv];
    let mut acc_y = vec![0.0f64; nv];
    let mut acc_w = vec![0.0f64; nv];
    let mut accepted = false;

    for _ in 0..iters {
        acc_x.fill(0.0);
        acc_y.fill(0.0);
        acc_w.fill(0.0);
        for (i, &lt) in tris.iter().enumerate() {
            let w = weights[i];
            if w <= 0.0 {
                continue;
            }
            let q = iso_tris[i];
            let u = [u_pos[lt[0]], u_pos[lt[1]], u_pos[lt[2]]];
            let qcx = (q[0][0] + q[1][0] + q[2][0]) / 3.0;
            let qcy = (q[0][1] + q[1][1] + q[2][1]) / 3.0;
            let ucx = (u[0][0] + u[1][0] + u[2][0]) / 3.0;
            let ucy = (u[0][1] + u[1][1] + u[2][1]) / 3.0;

            let mut c_sum = 0.0;
            let mut s_sum = 0.0;
            for k in 0..3 {
                let qx = q[k][0] - qcx;
                let qy = q[k][1] - qcy;
                let ux = u[k][0] - ucx;
                let uy = u[k][1] - ucy;
                c_sum += qx * ux + qy * uy;
                s_sum += qx * uy - qy * ux;
            }
            let norm = (c_sum * c_sum + s_sum * s_sum).sqrt();
            if norm < 1e-12 {
                continue;
            }
            let cos_t = c_sum / norm;
            let sin_t = s_sum / norm;
            for k in 0..3 {
                let qx = q[k][0] - qcx;
                let qy = q[k][1] - qcy;
                let tx = ucx + cos_t * qx - sin_t * qy;
                let ty = ucy + sin_t * qx + cos_t * qy;
                let v = lt[k];
                acc_x[v] += w * tx;
                acc_y[v] += w * ty;
                acc_w[v] += w;
            }
        }

        let mut cand = u_pos.to_vec();
        for v in 0..nv {
            if pinned.get(v).copied().unwrap_or(false) {
                continue; // K-MAT1: pinned verts never move.
            }
            if acc_w[v] > 1e-14 {
                let nx = acc_x[v] / acc_w[v];
                let ny = acc_y[v] / acc_w[v];
                cand[v] = [
                    u_pos[v][0] + 0.65 * (nx - u_pos[v][0]),
                    u_pos[v][1] + 0.65 * (ny - u_pos[v][1]),
                ];
            }
        }

        let mut ok = true;
        for (i, &lt) in tris.iter().enumerate() {
            if weights[i] <= 0.0 {
                continue;
            }
            let a2 = signed_area2(cand[lt[0]], cand[lt[1]], cand[lt[2]]);
            if !a2.is_finite() || (!flip_iso && a2 <= 1e-11) || (flip_iso && a2 >= -1e-11) {
                ok = false;
                break;
            }
        }
        if ok {
            u_pos.copy_from_slice(&cand);
            accepted = true;
        } else {
            break;
        }
    }
    accepted
}
