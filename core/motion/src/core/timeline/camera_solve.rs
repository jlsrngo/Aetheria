//! Camera solving (`aetheria-motion`, roadmap M11) — deterministic camera resection
//! and refinement from 2D/3D correspondences, in the spirit of Blender's libmv
//! multiview/bundle-adjustment pipeline (`intern/libmv/libmv/multiview`):
//!
//! - **PnP resection**: Direct Linear Transform (DLT) recovers a camera pose
//!   `X_cam = R * X_world + t` from known 3D points and normalized 2D observations.
//! - **Triangulation**: DLT multi-view point reconstruction from camera poses.
//! - **Bundle adjustment**: Levenberg-Marquardt refinement of cameras + points with a
//!   numeric Jacobian (no external linear-algebra dependency).
//!
//! Observation convention: normalized image coordinates (`u = x/z`, `v = y/z` in camera
//! space), i.e. principal point at origin and focal length 1 — exactly what
//! [`super::tracking_solve`] tracks in pixel space after calibration normalization.

use glam::{Mat3, Quat, Vec2, Vec3};
use serde::{Deserialize, Serialize};

/// World-to-camera pose: `X_cam = R * X_world + t`, normalized projection `u = x/z, v = y/z`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CameraPose {
    pub rotation: Mat3,
    pub translation: Vec3,
}

impl CameraPose {
    pub fn identity() -> Self {
        Self {
            rotation: Mat3::IDENTITY,
            translation: Vec3::ZERO,
        }
    }

    /// Projects a world point to normalized image coordinates (`None` when behind/at camera).
    pub fn project(&self, point: Vec3) -> Option<Vec2> {
        let pc = self.rotation * point + self.translation;
        if pc.z <= 1e-6 {
            None
        } else {
            Some(Vec2::new(pc.x / pc.z, pc.y / pc.z))
        }
    }
}

fn solve_dense(a_in: &[Vec<f64>], b_in: &[f64]) -> Option<Vec<f64>> {
    let n = b_in.len();
    if n == 0 || a_in.len() != n || a_in.iter().any(|r| r.len() != n) {
        return None;
    }
    let mut a: Vec<Vec<f64>> = a_in.to_vec();
    let mut b: Vec<f64> = b_in.to_vec();
    for col in 0..n {
        let mut piv = col;
        let mut best = a[col][col].abs();
        for r in (col + 1)..n {
            if a[r][col].abs() > best {
                best = a[r][col].abs();
                piv = r;
            }
        }
        if best < 1e-13 {
            return None;
        }
        if piv != col {
            a.swap(col, piv);
            b.swap(col, piv);
        }
        let inv_piv = 1.0 / a[col][col];
        for r in (col + 1)..n {
            let factor = a[r][col] * inv_piv;
            if factor != 0.0 {
                for c in col..n {
                    a[r][c] -= factor * a[col][c];
                }
                b[r] -= factor * b[col];
            }
        }
    }
    let mut x = vec![0.0f64; n];
    for i in (0..n).rev() {
        let mut sum = b[i];
        for c in (i + 1)..n {
            sum -= a[i][c] * x[c];
        }
        x[i] = sum / a[i][i];
    }
    Some(x)
}

/// Smallest-eigenvalue eigenvector of a symmetric matrix via shifted inverse iteration.
fn smallest_eigenvector_sym(a: &[Vec<f64>]) -> Option<Vec<f64>> {
    let n = a.len();
    if n == 0 || a.iter().any(|r| r.len() != n) {
        return None;
    }
    let trace: f64 = (0..n).map(|i| a[i][i]).sum();
    let shift = 1e-9 * (trace / n as f64).abs().max(1.0);
    let mut shifted: Vec<Vec<f64>> = a.to_vec();
    for i in 0..n {
        shifted[i][i] += shift;
    }
    let mut x: Vec<f64> = (0..n)
        .map(|i| (((i as u64).wrapping_mul(2654435761) % 1000) as f64) / 1000.0 - 0.5)
        .collect();
    let normalize = |v: &mut Vec<f64>| {
        let norm = v.iter().map(|c| c * c).sum::<f64>().sqrt();
        if norm > 1e-300 {
            for c in v.iter_mut() {
                *c /= norm;
            }
        }
    };
    normalize(&mut x);
    for _ in 0..500 {
        let mut y = solve_dense(&shifted, &x)?;
        normalize(&mut y);
        if y.iter().zip(x.iter()).map(|(a, b)| a * b).sum::<f64>() < 0.0 {
            for c in y.iter_mut() {
                *c = -*c;
            }
        }
        let delta: f64 = y.iter().zip(x.iter()).map(|(a, b)| (a - b).abs()).sum();
        x = y;
        if delta < 1e-13 {
            break;
        }
    }
    Some(x)
}

fn mat3_rows(m: &Mat3) -> [[f64; 3]; 3] {
    let c = m.to_cols_array();
    [
        [c[0] as f64, c[3] as f64, c[6] as f64],
        [c[1] as f64, c[4] as f64, c[7] as f64],
        [c[2] as f64, c[5] as f64, c[8] as f64],
    ]
}

/// Solves a camera pose from 3D-2D correspondences via DLT resection (normalized coords).
pub fn solve_camera_pnp(points3d: &[Vec3], points2d: &[Vec2]) -> Result<CameraPose, String> {
    if points3d.len() != points2d.len() {
        return Err("[CHECK] PnP inputs have mismatched lengths".into());
    }
    if points3d.len() < 6 {
        return Err("[CHECK] PnP needs at least 6 correspondences".into());
    }
    if points3d.iter().any(|p| !p.is_finite()) || points2d.iter().any(|p| !p.is_finite()) {
        return Err("[CHECK] PnP inputs contain NaN/Inf".into());
    }
    // Accumulate A^T A for the 12-parameter projection matrix P (row-major).
    let mut ata = vec![vec![0.0f64; 12]; 12];
    let mut add_equation = |row: [f64; 12]| {
        for i in 0..12 {
            for j in 0..12 {
                ata[i][j] += row[i] * row[j];
            }
        }
    };
    for (p, uv) in points3d.iter().zip(points2d.iter()) {
        let (x, y, z) = (p.x as f64, p.y as f64, p.z as f64);
        let (u, v) = (uv.x as f64, uv.y as f64);
        add_equation([x, y, z, 1.0, 0.0, 0.0, 0.0, 0.0, -u * x, -u * y, -u * z, -u]);
        add_equation([0.0, 0.0, 0.0, 0.0, x, y, z, 1.0, -v * x, -v * y, -v * z, -v]);
    }
    let mut pvec = smallest_eigenvector_sym(&ata)
        .ok_or("[CHECK] PnP DLT system is singular (degenerate correspondences)")?;

    let m = [
        [pvec[0], pvec[1], pvec[2]],
        [pvec[4], pvec[5], pvec[6]],
        [pvec[8], pvec[9], pvec[10]],
    ];
    let det = m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1])
        - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
        + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0]);
    if det < 0.0 {
        for c in pvec.iter_mut() {
            *c = -*c;
        }
    }
    let row_norm = |r: [f64; 3]| (r[0] * r[0] + r[1] * r[1] + r[2] * r[2]).sqrt();
    let m_new = [
        [pvec[0], pvec[1], pvec[2]],
        [pvec[4], pvec[5], pvec[6]],
        [pvec[8], pvec[9], pvec[10]],
    ];
    let scale = (row_norm(m_new[0]) + row_norm(m_new[1]) + row_norm(m_new[2])) / 3.0;
    if !(scale > 1e-12) {
        return Err("[CHECK] PnP DLT scale collapsed".into());
    }
    // Orthonormalize rows (Gram-Schmidt), enforce right-handed rotation.
    let v3 = Vec3::new(m_new[2][0] as f32, m_new[2][1] as f32, m_new[2][2] as f32);
    let r3 = v3.normalize();
    let m1 = Vec3::new(m_new[0][0] as f32, m_new[0][1] as f32, m_new[0][2] as f32);
    let r1 = (m1 - r3 * m1.dot(r3)).normalize();
    let r2 = r3.cross(r1);
    let rotation = Mat3::from_cols(r1, r2, r3).transpose();
    let translation = Vec3::new(
        (pvec[3] / scale) as f32,
        (pvec[7] / scale) as f32,
        (pvec[11] / scale) as f32,
    );
    let pose = CameraPose {
        rotation,
        translation,
    };
    let front = points3d
        .iter()
        .filter(|p| (pose.rotation * **p + pose.translation).z > 0.0)
        .count();
    if front * 2 <= points3d.len() {
        return Err("[CHECK] PnP solution places most points behind the camera".into());
    }
    Ok(pose)
}

/// Triangulates one 3D point from multi-view normalized observations via DLT.
pub fn triangulate_point(
    cameras: &[CameraPose],
    observations: &[(usize, Vec2)],
) -> Result<Vec3, String> {
    if observations.len() < 2 {
        return Err("[CHECK] Triangulation needs at least 2 views".into());
    }
    let mut ata = vec![vec![0.0f64; 4]; 4];
    for &(cam_idx, uv) in observations {
        let cam = cameras
            .get(cam_idx)
            .ok_or_else(|| format!("[CHECK] Triangulation camera index {cam_idx} out of range"))?;
        if !uv.is_finite() {
            return Err("[CHECK] Triangulation observation is NaN/Inf".into());
        }
        let r = mat3_rows(&cam.rotation);
        let t = cam.translation;
        let rows = [
            [
                r[0][0] - uv.x as f64 * r[2][0],
                r[0][1] - uv.x as f64 * r[2][1],
                r[0][2] - uv.x as f64 * r[2][2],
                t.x as f64 - uv.x as f64 * t.z as f64,
            ],
            [
                r[1][0] - uv.y as f64 * r[2][0],
                r[1][1] - uv.y as f64 * r[2][1],
                r[1][2] - uv.y as f64 * r[2][2],
                t.y as f64 - uv.y as f64 * t.z as f64,
            ],
        ];
        for row in rows {
            for i in 0..4 {
                for j in 0..4 {
                    ata[i][j] += row[i] * row[j];
                }
            }
        }
    }
    let h = smallest_eigenvector_sym(&ata)
        .ok_or("[CHECK] Triangulation system is singular")?;
    if h[3].abs() < 1e-12 {
        return Err("[CHECK] Triangulation point at infinity".into());
    }
    Ok(Vec3::new(
        (h[0] / h[3]) as f32,
        (h[1] / h[3]) as f32,
        (h[2] / h[3]) as f32,
    ))
}

/// Mean reprojection error (normalized units) over all observations.
pub fn mean_reprojection_error(
    cameras: &[CameraPose],
    points: &[Vec3],
    observations: &[(usize, usize, Vec2)],
) -> Result<f64, String> {
    if observations.is_empty() {
        return Ok(0.0);
    }
    let mut sum = 0.0f64;
    for &(cam_idx, pt_idx, observed) in observations {
        let cam = cameras
            .get(cam_idx)
            .ok_or("[CHECK] Reprojection camera index out of range")?;
        let point = points
            .get(pt_idx)
            .ok_or("[CHECK] Reprojection point index out of range")?;
        let projected = cam
            .project(*point)
            .ok_or("[CHECK] Reprojection point behind camera")?;
        sum += (projected - observed).length() as f64;
    }
    Ok(sum / observations.len() as f64)
}

/// Bundle-adjustment parameters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct BundleAdjustmentConfig {
    pub iterations: usize,
    /// Levenberg damping added to the JTJ diagonal (relative).
    pub damping: f64,
}

impl Default for BundleAdjustmentConfig {
    fn default() -> Self {
        Self {
            iterations: 30,
            damping: 1e-3,
        }
    }
}

fn delta_rotation(w: Vec3) -> Mat3 {
    let angle = w.length();
    if angle < 1e-12 {
        Mat3::IDENTITY
    } else {
        Mat3::from_quat(Quat::from_axis_angle(w / angle, angle))
    }
}

/// Refines cameras + points jointly (Levenberg-Marquardt, numeric Jacobian) to minimize
/// reprojection error. Returns the final mean reprojection error.
pub fn bundle_adjust(
    cameras: &mut [CameraPose],
    points: &mut [Vec3],
    observations: &[(usize, usize, Vec2)],
    cfg: &BundleAdjustmentConfig,
) -> Result<f64, String> {
    if observations.is_empty() {
        return Ok(0.0);
    }
    let n_params = cameras.len() * 6 + points.len() * 3;
    if n_params == 0 || n_params > 1200 {
        return Err(format!("[CHECK] Bundle adjustment parameter count {n_params} unsupported"));
    }
    for &(c, p, _) in observations {
        if c >= cameras.len() || p >= points.len() {
            return Err("[CHECK] Bundle adjustment observation index out of range".into());
        }
    }

    let residuals = |cams: &[CameraPose], pts: &[Vec3]| -> Vec<f64> {
        let mut out = Vec::with_capacity(observations.len() * 2);
        for &(c, p, observed) in observations {
            match cams[c].project(pts[p]) {
                Some(proj) => {
                    out.push((proj.x - observed.x) as f64);
                    out.push((proj.y - observed.y) as f64);
                }
                None => {
                    out.push(1000.0);
                    out.push(1000.0);
                }
            }
        }
        out
    };

    let mut err = mean_reprojection_error(cameras, points, observations)?;
    for _ in 0..cfg.iterations.max(1) {
        if err < 1e-10 {
            break;
        }
        let r0 = residuals(cameras, points);
        let m = r0.len();
        // Numeric Jacobian (central differences per parameter block are too costly;
        // forward differences with fixed epsilons are deterministic and sufficient here).
        let mut jac = vec![vec![0.0f64; n_params]; m];
        let eps_rot = 1e-6f32;
        let eps_lin = 1e-6f32;
        for cam_idx in 0..cameras.len() {
            let base_rot = cameras[cam_idx].rotation;
            let base_t = cameras[cam_idx].translation;
            for k in 0..3 {
                let mut w = Vec3::ZERO;
                match k {
                    0 => w.x = eps_rot,
                    1 => w.y = eps_rot,
                    _ => w.z = eps_rot,
                }
                cameras[cam_idx].rotation = delta_rotation(w) * base_rot;
                let r1 = residuals(cameras, points);
                cameras[cam_idx].rotation = base_rot;
                for row in 0..m {
                    jac[row][cam_idx * 6 + k] = (r1[row] - r0[row]) / eps_rot as f64;
                }
            }
            for k in 0..3 {
                let mut t = base_t;
                match k {
                    0 => t.x += eps_lin,
                    1 => t.y += eps_lin,
                    _ => t.z += eps_lin,
                }
                cameras[cam_idx].translation = t;
                let r1 = residuals(cameras, points);
                cameras[cam_idx].translation = base_t;
                for row in 0..m {
                    jac[row][cam_idx * 6 + 3 + k] = (r1[row] - r0[row]) / eps_lin as f64;
                }
            }
        }
        let pt_offset = cameras.len() * 6;
        for pi in 0..points.len() {
            let base = points[pi];
            for k in 0..3 {
                let mut p = base;
                match k {
                    0 => p.x += eps_lin,
                    1 => p.y += eps_lin,
                    _ => p.z += eps_lin,
                }
                points[pi] = p;
                let r1 = residuals(cameras, points);
                points[pi] = base;
                for row in 0..m {
                    jac[row][pt_offset + pi * 3 + k] = (r1[row] - r0[row]) / eps_lin as f64;
                }
            }
        }
        // Normal equations (J^T J + lambda*diag) delta = -J^T r.
        let mut normal = vec![vec![0.0f64; n_params]; n_params];
        let mut rhs = vec![0.0f64; n_params];
        for row in 0..m {
            for i in 0..n_params {
                let ji = jac[row][i];
                if ji == 0.0 {
                    continue;
                }
                rhs[i] -= ji * r0[row];
                for j in i..n_params {
                    normal[i][j] += ji * jac[row][j];
                }
            }
        }
        for i in 0..n_params {
            for j in 0..i {
                normal[i][j] = normal[j][i];
            }
            normal[i][i] += cfg.damping.max(0.0) * (normal[i][i].abs() + 1.0);
        }
        let Some(delta) = solve_dense(&normal, &rhs) else {
            break;
        };
        for cam_idx in 0..cameras.len() {
            let b = cam_idx * 6;
            let w = Vec3::new(delta[b] as f32, delta[b + 1] as f32, delta[b + 2] as f32);
            cameras[cam_idx].rotation = delta_rotation(w) * cameras[cam_idx].rotation;
            cameras[cam_idx].translation += Vec3::new(
                delta[b + 3] as f32,
                delta[b + 4] as f32,
                delta[b + 5] as f32,
            );
        }
        for (pi, point) in points.iter_mut().enumerate() {
            let b = pt_offset + pi * 3;
            *point += Vec3::new(delta[b] as f32, delta[b + 1] as f32, delta[b + 2] as f32);
        }
        let new_err = match mean_reprojection_error(cameras, points, observations) {
            Ok(e) => e,
            Err(_) => {
                err = f64::INFINITY;
                break;
            }
        };
        if new_err >= err {
            err = new_err;
            break;
        }
        err = new_err;
    }
    Ok(err)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synthetic_points() -> Vec<Vec3> {
        let mut pts = Vec::new();
        for i in 0..12 {
            let x = -1.0 + (i % 4) as f32 * 0.7;
            let y = -0.8 + ((i / 4) % 3) as f32 * 0.8;
            let z = 3.5 + (i % 2) as f32 * 0.7;
            pts.push(Vec3::new(x, y, z));
        }
        pts
    }

    fn true_camera() -> CameraPose {
        let q = Quat::from_rotation_y(0.15) * Quat::from_rotation_x(-0.05);
        CameraPose {
            rotation: Mat3::from_quat(q),
            translation: Vec3::new(-0.4, 0.1, 0.2),
        }
    }

    #[test]
    fn pnp_recovers_pose_from_correspondences() {
        let points = synthetic_points();
        let cam = true_camera();
        let obs: Vec<Vec2> = points.iter().map(|p| cam.project(*p).unwrap()).collect();
        let recovered = solve_camera_pnp(&points, &obs).unwrap();
        let err = mean_reprojection_error(&[recovered.clone()], &points, &obs.iter().enumerate().map(|(i, o)| (0, i, *o)).collect::<Vec<_>>()).unwrap();
        assert!(err < 1e-3, "pnp reprojection err={err}");
        // Rotation agreement: R_rec * R_true^T should be near identity.
        let rel = recovered.rotation * cam.rotation.transpose();
        let trace = rel.to_cols_array()[0] + rel.to_cols_array()[4] + rel.to_cols_array()[8];
        let angle = ((trace - 1.0) * 0.5).clamp(-1.0, 1.0).acos();
        assert!(angle < 0.02, "rotation angle diff={angle}");
        assert!((recovered.translation - cam.translation).length() < 0.05);

        assert!(solve_camera_pnp(&points[..4], &obs[..4]).is_err());
    }

    #[test]
    fn triangulation_and_bundle_adjustment_refine_to_exact_observations() {
        let points = synthetic_points();
        let cam1 = CameraPose::identity();
        let cam2 = true_camera();
        let cameras = vec![cam1.clone(), cam2.clone()];
        let mut obs = Vec::new();
        for (i, p) in points.iter().enumerate() {
            obs.push((0usize, i, cam1.project(*p).unwrap()));
            obs.push((1usize, i, cam2.project(*p).unwrap()));
        }

        // Triangulation from the two exact cameras recovers the points.
        for (i, p) in points.iter().enumerate() {
            let recovered = triangulate_point(
                &cameras,
                &[(0, obs[2 * i].2), (1, obs[2 * i + 1].2)],
            )
            .unwrap();
            assert!((recovered - *p).length() < 1e-3, "point {i}: {recovered} vs {p}");
        }

        // Perturb structure + second camera, then bundle-adjust back to (near) zero.
        let mut moved_points = points.clone();
        for (i, p) in moved_points.iter_mut().enumerate() {
            if i % 2 == 0 {
                p.x += 0.05;
                p.y -= 0.03;
            }
        }
        let mut moved_cams = cameras.clone();
        moved_cams[1].translation += Vec3::new(0.03, -0.02, 0.01);
        let initial_err = mean_reprojection_error(&moved_cams, &moved_points, &obs).unwrap();
        assert!(initial_err > 1e-3, "perturbation should create measurable error: {initial_err}");

        let final_err = bundle_adjust(
            &mut moved_cams,
            &mut moved_points,
            &obs,
            &BundleAdjustmentConfig {
                iterations: 40,
                damping: 1e-4,
            },
        )
        .unwrap();
        assert!(final_err < initial_err * 0.1, "initial={initial_err} final={final_err}");
        assert!(final_err < 1e-3, "final={final_err}");
    }
}
