//! 3D 7-point Poisson Preconditioned Conjugate Gradient (PCG) solver with MIC(0) preconditioner
//! (Bridson, *Fluid Simulation for Computer Graphics*, §5.3) for FLIP liquid & Mantaflow gas pressure projection.

/// Symmetric sparse 7-point Poisson linear system `A * p = b` on a 3D grid `[nx, ny, nz]`.
/// Only `+X`, `+Y`, `+Z` off-diagonal negative couplings (`-ax`, `-ay`, `-az`) and diagonal `adiag`
/// are stored so matrix-vector products and MIC(0) solves remain zero-allocation during iterations.
pub(crate) struct PoissonGrid3D {
    pub dims: [usize; 3],
    pub active: Vec<bool>,
    pub adiag: Vec<f32>,
    pub a_px: Vec<f32>,
    pub a_py: Vec<f32>,
    pub a_pz: Vec<f32>,
}

impl PoissonGrid3D {
    pub(crate) fn new(dims: [usize; 3]) -> Self {
        let n = dims[0] * dims[1] * dims[2];
        Self {
            dims,
            active: vec![false; n],
            adiag: vec![0.0; n],
            a_px: vec![0.0; n],
            a_py: vec![0.0; n],
            a_pz: vec![0.0; n],
        }
    }

    #[inline]
    pub(crate) fn idx(&self, x: usize, y: usize, z: usize) -> usize {
        (z * self.dims[1] + y) * self.dims[0] + x
    }

    /// Solves `A * p = b` via MIC(0)-preconditioned Conjugate Gradient, stopping when
    /// `||r||_inf <= tol` or `max_iters` is reached.
    pub(crate) fn solve_pcg(&self, b: &[f32], p: &mut [f32], max_iters: usize, tol: f32) -> usize {
        let [nx, ny, nz] = self.dims;
        let n = nx * ny * nz;
        p.fill(0.0);
        if n == 0 || b.len() != n {
            return 0;
        }

        let mut max_b = 0.0f32;
        for i in 0..n {
            if self.active[i] && self.adiag[i] > 1e-12 {
                max_b = max_b.max(b[i].abs());
            }
        }
        if max_b <= tol {
            return 0;
        }

        // Build Modified Incomplete Cholesky MIC(0) inverse-diagonal factor (Bridson Fig. 5.3).
        let mut precon = vec![0.0f32; n];
        const TAU: f32 = 0.97;
        const SIGMA: f32 = 0.25;
        let sy = nx;
        let sz = nx * ny;
        for z in 0..nz {
            for y in 0..ny {
                for x in 0..nx {
                    let i = (z * ny + y) * nx + x;
                    if !self.active[i] || self.adiag[i] <= 1e-12 {
                        continue;
                    }
                    let mut e = self.adiag[i];
                    if x > 0 && self.active[i - 1] {
                        let px = self.a_px[i - 1] * precon[i - 1];
                        let py = self.a_py[i - 1] * precon[i - 1];
                        let pz = self.a_pz[i - 1] * precon[i - 1];
                        e -= px * px + TAU * px * (py + pz);
                    }
                    if y > 0 && self.active[i - sy] {
                        let px = self.a_px[i - sy] * precon[i - sy];
                        let py = self.a_py[i - sy] * precon[i - sy];
                        let pz = self.a_pz[i - sy] * precon[i - sy];
                        e -= py * py + TAU * py * (px + pz);
                    }
                    if z > 0 && self.active[i - sz] {
                        let px = self.a_px[i - sz] * precon[i - sz];
                        let py = self.a_py[i - sz] * precon[i - sz];
                        let pz = self.a_pz[i - sz] * precon[i - sz];
                        e -= pz * pz + TAU * pz * (px + py);
                    }
                    if e < SIGMA * self.adiag[i] {
                        e = self.adiag[i];
                    }
                    precon[i] = 1.0 / e.max(1e-12).sqrt();
                }
            }
        }

        let apply_precon = |r: &[f32], q: &mut [f32], z: &mut [f32]| {
            q.fill(0.0);
            z.fill(0.0);
            // Forward solve L * q = r
            for zz in 0..nz {
                for yy in 0..ny {
                    for xx in 0..nx {
                        let i = (zz * ny + yy) * nx + xx;
                        if !self.active[i] || precon[i] == 0.0 {
                            continue;
                        }
                        let mut t = r[i];
                        if xx > 0 && self.active[i - 1] {
                            t += self.a_px[i - 1] * precon[i - 1] * q[i - 1];
                        }
                        if yy > 0 && self.active[i - sy] {
                            t += self.a_py[i - sy] * precon[i - sy] * q[i - sy];
                        }
                        if zz > 0 && self.active[i - sz] {
                            t += self.a_pz[i - sz] * precon[i - sz] * q[i - sz];
                        }
                        q[i] = t * precon[i];
                    }
                }
            }
            // Backward solve L^T * z = q
            for zz in (0..nz).rev() {
                for yy in (0..ny).rev() {
                    for xx in (0..nx).rev() {
                        let i = (zz * ny + yy) * nx + xx;
                        if !self.active[i] || precon[i] == 0.0 {
                            continue;
                        }
                        let mut t = q[i];
                        if xx + 1 < nx && self.active[i + 1] {
                            t += self.a_px[i] * precon[i] * z[i + 1];
                        }
                        if yy + 1 < ny && self.active[i + sy] {
                            t += self.a_py[i] * precon[i] * z[i + sy];
                        }
                        if zz + 1 < nz && self.active[i + sz] {
                            t += self.a_pz[i] * precon[i] * z[i + sz];
                        }
                        z[i] = t * precon[i];
                    }
                }
            }
        };

        let apply_a = |v: &[f32], out: &mut [f32]| {
            for zz in 0..nz {
                for yy in 0..ny {
                    for xx in 0..nx {
                        let i = (zz * ny + yy) * nx + xx;
                        if !self.active[i] || self.adiag[i] <= 1e-12 {
                            out[i] = 0.0;
                            continue;
                        }
                        let mut sum = self.adiag[i] * v[i];
                        if xx > 0 && self.active[i - 1] {
                            sum -= self.a_px[i - 1] * v[i - 1];
                        }
                        if xx + 1 < nx && self.active[i + 1] {
                            sum -= self.a_px[i] * v[i + 1];
                        }
                        if yy > 0 && self.active[i - sy] {
                            sum -= self.a_py[i - sy] * v[i - sy];
                        }
                        if yy + 1 < ny && self.active[i + sy] {
                            sum -= self.a_py[i] * v[i + sy];
                        }
                        if zz > 0 && self.active[i - sz] {
                            sum -= self.a_pz[i - sz] * v[i - sz];
                        }
                        if zz + 1 < nz && self.active[i + sz] {
                            sum -= self.a_pz[i] * v[i + sz];
                        }
                        out[i] = sum;
                    }
                }
            }
        };

        let mut r = vec![0.0f32; n];
        for i in 0..n {
            if self.active[i] && self.adiag[i] > 1e-12 {
                r[i] = b[i];
            }
        }
        let mut z = vec![0.0f32; n];
        let mut q = vec![0.0f32; n];
        apply_precon(&r, &mut q, &mut z);
        let mut s = z.clone();
        let mut sigma = 0.0f64;
        for i in 0..n {
            sigma += (z[i] as f64) * (r[i] as f64);
        }
        if sigma <= 1e-30 || !sigma.is_finite() {
            return 0;
        }

        let iters = max_iters.max(1);
        let mut used = 0usize;
        for k in 0..iters {
            used = k + 1;
            apply_a(&s, &mut q);
            let mut denom = 0.0f64;
            for i in 0..n {
                denom += (q[i] as f64) * (s[i] as f64);
            }
            if denom.abs() <= 1e-30 || !denom.is_finite() {
                break;
            }
            let alpha = (sigma / denom) as f32;
            let mut r_inf = 0.0f32;
            for i in 0..n {
                if self.active[i] {
                    p[i] += alpha * s[i];
                    r[i] -= alpha * q[i];
                    r_inf = r_inf.max(r[i].abs());
                }
            }
            if r_inf <= tol {
                break;
            }
            apply_precon(&r, &mut q, &mut z);
            let mut sigma_new = 0.0f64;
            for i in 0..n {
                sigma_new += (z[i] as f64) * (r[i] as f64);
            }
            if sigma_new.abs() <= 1e-30 || !sigma_new.is_finite() {
                break;
            }
            let beta = (sigma_new / sigma) as f32;
            for i in 0..n {
                s[i] = z[i] + beta * s[i];
            }
            sigma = sigma_new;
        }
        used
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mic0_pcg_solves_3d_dirichlet_poisson_in_few_iterations() {
        let dims = [12, 12, 12];
        let mut g = PoissonGrid3D::new(dims);
        let n = dims[0] * dims[1] * dims[2];
        let mut rhs = vec![0.0f32; n];
        for z in 0..dims[2] {
            for y in 0..dims[1] {
                for x in 0..dims[0] {
                    let i = g.idx(x, y, z);
                    g.active[i] = true;
                    g.adiag[i] = 6.0;
                    g.a_px[i] = if x + 1 < dims[0] { 1.0 } else { 0.0 };
                    g.a_py[i] = if y + 1 < dims[1] { 1.0 } else { 0.0 };
                    g.a_pz[i] = if z + 1 < dims[2] { 1.0 } else { 0.0 };
                    let dx = x as f32 - 5.5;
                    let dy = y as f32 - 5.5;
                    let dz = z as f32 - 5.5;
                    rhs[i] = (-(dx * dx + dy * dy + dz * dz) * 0.25).exp();
                }
            }
        }
        let mut p = vec![0.0f32; n];
        let iters = g.solve_pcg(&rhs, &mut p, 80, 1e-4);
        assert!(iters <= 30, "MIC(0) PCG should converge rapidly on 12^3 grid, took {iters}");
        assert!(p.iter().all(|v| v.is_finite()));
        // Check residual ||A p - rhs||_inf < 1e-3
        let mut max_res = 0.0f32;
        for z in 0..dims[2] {
            for y in 0..dims[1] {
                for x in 0..dims[0] {
                    let i = g.idx(x, y, z);
                    let mut ap = 6.0 * p[i];
                    if x > 0 { ap -= p[g.idx(x - 1, y, z)]; }
                    if x + 1 < dims[0] { ap -= p[g.idx(x + 1, y, z)]; }
                    if y > 0 { ap -= p[g.idx(x, y - 1, z)]; }
                    if y + 1 < dims[1] { ap -= p[g.idx(x, y + 1, z)]; }
                    if z > 0 { ap -= p[g.idx(x, y, z - 1)]; }
                    if z + 1 < dims[2] { ap -= p[g.idx(x, y, z + 1)]; }
                    max_res = max_res.max((ap - rhs[i]).abs());
                }
            }
        }
        assert!(max_res < 5e-4, "residual too high: {max_res}");
    }
}
