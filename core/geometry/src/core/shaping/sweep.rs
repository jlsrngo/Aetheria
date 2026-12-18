//! Variable multi-profile 3D rail sweep and non-linear tapered curve sweep.
//!
//! Pure-CPU, deterministic, WASM-safe module for `core/geometry`:
//! - Morphs smoothly between arbitrary 2D cross-section profiles along a 3D rail using
//!   arc-length resampling, deterministic seam alignment, Catmull-Rom cubic interpolation,
//!   and parallel-transport frames (`primitives::add_sweep_rings`).
//! - Guarantees watertight caps (for open rails) and consistent outward winding.

use crate::math::Vec3;
use crate::mesh::PolyMesh;
use smallvec::SmallVec;
use smallvec::smallvec;

fn poly_area_2d(pts: &[(f64, f64)]) -> f64 {
    let mut a = 0.0;
    let n = pts.len();
    for i in 0..n {
        let (x0, y0) = pts[i];
        let (x1, y1) = pts[(i + 1) % n];
        a += x0 * y1 - x1 * y0;
    }
    0.5 * a
}

/// Normalize a 2D closed polygon to CCW winding, rotate its starting vertex to the
/// point closest to angle 0 (+X ray) for consistent cross-section seam alignment,
/// and resample uniformly by arc length to exactly `target_count` vertices.
fn normalize_and_resample_profile(raw: &[(f64, f64)], target_count: usize) -> Result<Vec<(f64, f64)>, String> {
    if raw.len() < 3 {
        return Err("variable sweep profile requires >= 3 points".into());
    }
    for &(x, y) in raw {
        if !x.is_finite() || !y.is_finite() {
            return Err("variable sweep profile contains non-finite coordinate".into());
        }
    }
    let mut pts = raw.to_vec();
    let area = poly_area_2d(&pts);
    if area.abs() < 1e-12 {
        return Err("variable sweep profile has zero area".into());
    }
    if area < 0.0 {
        pts.reverse();
    }

    // Compute centroid and rotate vertex index so index 0 aligns closest to +X angle (0 rad).
    let inv_n = 1.0 / (pts.len() as f64);
    let cx = pts.iter().map(|p| p.0).sum::<f64>() * inv_n;
    let cy = pts.iter().map(|p| p.1).sum::<f64>() * inv_n;
    let mut start_idx = 0usize;
    let mut best_ang = f64::INFINITY;
    for (i, &(x, y)) in pts.iter().enumerate() {
        let ang = (y - cy).atan2(x - cx).abs();
        if ang < best_ang {
            best_ang = ang;
            start_idx = i;
        }
    }
    pts.rotate_left(start_idx);

    // Build cumulative closed perimeter table.
    let n = pts.len();
    let mut cum = Vec::with_capacity(n + 1);
    cum.push(0.0f64);
    let mut total = 0.0f64;
    for i in 0..n {
        let a = pts[i];
        let b = pts[(i + 1) % n];
        total += (b.0 - a.0).hypot(b.1 - a.1);
        cum.push(total);
    }
    if total < 1e-12 {
        return Err("variable sweep profile perimeter is degenerate".into());
    }

    let mut out = Vec::with_capacity(target_count);
    let mut seg = 0usize;
    for k in 0..target_count {
        let s = (k as f64 / target_count as f64) * total;
        while seg + 1 < n && cum[seg + 1] < s {
            seg += 1;
        }
        let s0 = cum[seg];
        let s1 = cum[seg + 1];
        let t = if (s1 - s0).abs() > 1e-12 {
            ((s - s0) / (s1 - s0)).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let a = pts[seg];
        let b = pts[(seg + 1) % n];
        out.push((a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t));
    }
    Ok(out)
}

/// Evaluate Catmull-Rom / monotone-clamped cubic Hermite interpolation for scalar keyframes.
fn eval_hermite_2d(
    stations: &[(f64, Vec<(f64, f64)>)],
    u: f64,
    out: &mut [(f64, f64)],
) {
    let m = stations.len();
    if u <= stations[0].0 {
        out.copy_from_slice(&stations[0].1);
        return;
    }
    if u >= stations[m - 1].0 {
        out.copy_from_slice(&stations[m - 1].1);
        return;
    }

    // Locate segment [i, i + 1]
    let mut i = 0usize;
    while i + 1 < m && stations[i + 1].0 < u {
        i += 1;
    }
    let u0 = stations[i].0;
    let u1 = stations[i + 1].0;
    let du = (u1 - u0).max(1e-12);
    let t = ((u - u0) / du).clamp(0.0, 1.0);

    if m == 2 {
        for (k, dst) in out.iter_mut().enumerate() {
            let p0 = stations[0].1[k];
            let p1 = stations[1].1[k];
            *dst = (p0.0 + (p1.0 - p0.0) * t, p0.1 + (p1.1 - p0.1) * t);
        }
        return;
    }

    let t2 = t * t;
    let t3 = t2 * t;
    let h00 = 2.0 * t3 - 3.0 * t2 + 1.0;
    let h10 = t3 - 2.0 * t2 + t;
    let h01 = -2.0 * t3 + 3.0 * t2;
    let h11 = t3 - t2;

    let i_prev = i.saturating_sub(1);
    let i_next = (i + 2).min(m - 1);
    let du_prev = (stations[i + 1].0 - stations[i_prev].0).max(1e-12);
    let du_next = (stations[i_next].0 - stations[i].0).max(1e-12);

    for (k, dst) in out.iter_mut().enumerate() {
        let p_prev = stations[i_prev].1[k];
        let p0 = stations[i].1[k];
        let p1 = stations[i + 1].1[k];
        let p_next = stations[i_next].1[k];

        // Centripetal-bounded tangent scaled by segment span `du` to prevent overshoot.
        let m0x = if i == 0 {
            p1.0 - p0.0
        } else {
            ((p1.0 - p_prev.0) / du_prev) * du
        };
        let m0y = if i == 0 {
            p1.1 - p0.1
        } else {
            ((p1.1 - p_prev.1) / du_prev) * du
        };
        let m1x = if i + 1 == m - 1 {
            p1.0 - p0.0
        } else {
            ((p_next.0 - p0.0) / du_next) * du
        };
        let m1y = if i + 1 == m - 1 {
            p1.1 - p0.1
        } else {
            ((p_next.1 - p0.1) / du_next) * du
        };

        // Clamp tangents to 1.5x secant magnitude to guarantee overshoot-free organic transitions.
        let sec_x = p1.0 - p0.0;
        let sec_y = p1.1 - p0.1;
        let m0x = clamp_tangent(m0x, sec_x);
        let m0y = clamp_tangent(m0y, sec_y);
        let m1x = clamp_tangent(m1x, sec_x);
        let m1y = clamp_tangent(m1y, sec_y);

        dst.0 = h00 * p0.0 + h10 * m0x + h01 * p1.0 + h11 * m1x;
        dst.1 = h00 * p0.1 + h10 * m0y + h01 * p1.1 + h11 * m1y;
    }
}

#[inline]
fn clamp_tangent(m: f64, secant: f64) -> f64 {
    let lim = secant.abs() * 1.5 + 1e-6;
    m.clamp(-lim, lim)
}

/// Sweep a variable sequence of 2D cross-section profiles along a 3D rail curve.
///
/// - `key_profiles`: slice of `(u, profile_2d)` stations with `u` in `[0.0, 1.0]`, strictly increasing.
/// - `path`: 3D rail spine points (`2..=256`).
/// - `twist_deg`: progressive axial twist in degrees from `u=0` to `u=1`.
/// - `closed`: whether the rail forms a closed loop.
pub fn make_variable_profile_sweep(
    key_profiles: &[(f64, Vec<(f64, f64)>)],
    path: &[Vec3],
    twist_deg: f64,
    closed: bool,
    op_id: u32,
) -> Result<PolyMesh, String> {
    make_variable_profile_sweep_tilts(key_profiles, path, twist_deg, &[], closed, op_id)
}

/// Variable-profile sweep with optional per-path-point tilt overrides (`point_tilts_deg`) added to `twist_deg`.
pub fn make_variable_profile_sweep_tilts(
    key_profiles: &[(f64, Vec<(f64, f64)>)],
    path: &[Vec3],
    twist_deg: f64,
    point_tilts_deg: &[f64],
    closed: bool,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if key_profiles.len() < 2 {
        return Err("variable sweep requires >= 2 profile stations".into());
    }
    if path.len() < 2 {
        return Err("variable sweep requires >= 2 path points".into());
    }
    if path.len() > 256 {
        return Err("variable sweep path exceeds 256 points".into());
    }
    if !twist_deg.is_finite() {
        return Err("variable sweep twist_deg must be finite".into());
    }
    if !point_tilts_deg.is_empty() && point_tilts_deg.len() != path.len() {
        return Err("[CHECK] variable sweep point_tilts_deg length mismatch".into());
    }

    // Validate strictly increasing finite `u` stations.
    let mut prev_u = -1.0f64;
    for &(u, _) in key_profiles {
        if !u.is_finite() || !(0.0..=1.0).contains(&u) {
            return Err(format!("variable sweep station u={u} out of [0, 1]"));
        }
        if u <= prev_u + 1e-9 {
            return Err("variable sweep station parameters must be strictly increasing".into());
        }
        prev_u = u;
    }

    let target_np = key_profiles
        .iter()
        .map(|(_, p)| p.len())
        .max()
        .unwrap_or(8)
        .clamp(3, 128);

    let mut stations: Vec<(f64, Vec<(f64, f64)>)> = Vec::with_capacity(key_profiles.len());
    for (u, prof) in key_profiles {
        stations.push((*u, normalize_and_resample_profile(prof, target_np)?));
    }

    // Chord-length parametrization along the 3D rail so curved/dense bends interpolate evenly.
    let n = path.len();
    let mut arc = Vec::with_capacity(n);
    arc.push(0.0f64);
    let mut total_len = 0.0f64;
    for i in 1..n {
        total_len += (path[i] - path[i - 1]).len();
        arc.push(total_len);
    }
    if total_len < 1e-9 {
        return Err("variable sweep path has zero length".into());
    }
    let u_at: Vec<f64> = arc.iter().map(|&a| (a / total_len).clamp(0.0, 1.0)).collect();

    let twist_rad = twist_deg.to_radians();
    let mut m = PolyMesh::new();
    let rings = crate::primitives::add_sweep_rings(&mut m, path, closed, Vec3::Z, "sweep", &|i| {
        let u = u_at[i];
        let mut interp = vec![(0.0, 0.0); target_np];
        eval_hermite_2d(&stations, u, &mut interp);
        let extra_rad = point_tilts_deg.get(i).copied().unwrap_or(0.0).to_radians();
        let (st, ct) = (twist_rad * u + extra_rad).sin_cos();
        interp
            .into_iter()
            .map(|(px, py)| (px * ct - py * st, px * st + py * ct))
            .collect()
    })?;

    let seg_count = if closed { n } else { n - 1 };
    for i in 0..seg_count {
        let ni = (i + 1) % n;
        for j in 0..target_np {
            let nj = (j + 1) % target_np;
            m.add_face(
                smallvec![rings[i][j], rings[ni][j], rings[ni][nj], rings[i][nj]],
                op_id,
                Some("sweep"),
            );
        }
    }
    if !closed {
        let start_cap: SmallVec<[usize; 4]> = rings[0].iter().copied().collect();
        m.add_face(start_cap, op_id, Some("cap_start"));
        let end_cap: SmallVec<[usize; 4]> = rings[n - 1].iter().rev().copied().collect();
        m.add_face(end_cap, op_id, Some("cap_end"));
    }
    m.ensure_outward_winding();
    Ok(m)
}

/// Sweep a single 2D profile along a 3D rail with a non-linear taper curve `scale_keys = [(u, scale), ...]`.
pub fn make_tapered_curve_sweep(
    profile_2d: &[(f64, f64)],
    path: &[Vec3],
    scale_keys: &[(f64, f64)],
    twist_deg: f64,
    closed: bool,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if scale_keys.len() < 2 {
        return Err("tapered sweep requires >= 2 scale keyframes".into());
    }
    let mut stations = Vec::with_capacity(scale_keys.len());
    for &(u, raw_s) in scale_keys {
        if !raw_s.is_finite() || raw_s <= 0.0 {
            return Err(format!("[CHECK] tapered sweep scale={raw_s} must be finite and positive"));
        }
        let scaled: Vec<(f64, f64)> = profile_2d.iter().map(|&(x, y)| (x * raw_s, y * raw_s)).collect();
        stations.push((u, scaled));
    }
    make_variable_profile_sweep(&stations, path, twist_deg, closed, op_id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::invariants::MeshInvariants;
    use crate::verify::mesh_deterministic_hash;
    use std::f64::consts::PI;

    #[test]
    fn square_to_circle_variable_sweep_is_watertight_and_deterministic() {
        let square = vec![(-0.2, -0.2), (0.2, -0.2), (0.2, 0.2), (-0.2, 0.2)];
        let circle: Vec<(f64, f64)> = (0..12)
            .map(|i| {
                let a = 2.0 * PI * (i as f64) / 12.0;
                (0.12 * a.cos(), 0.12 * a.sin())
            })
            .collect();
        let path = vec![
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 0.1, 0.4),
            Vec3::new(0.15, 0.2, 0.8),
            Vec3::new(0.35, 0.25, 1.2),
        ];
        let m1 = make_variable_profile_sweep(
            &[(0.0, square.clone()), (1.0, circle.clone())],
            &path,
            15.0,
            false,
            1,
        )
        .expect("variable sweep");
        let m2 = make_variable_profile_sweep(
            &[(0.0, square), (1.0, circle)],
            &path,
            15.0,
            false,
            1,
        )
        .expect("variable sweep repeat");

        assert_eq!(mesh_deterministic_hash(&m1), mesh_deterministic_hash(&m2));
        let inv = MeshInvariants::compute(&m1);
        assert!(inv.watertight, "expected watertight sweep: {inv:?}");
        assert_eq!(inv.non_manifold_edges, 0);
        assert!(inv.consistent_winding);
        assert!(inv.volume > 0.05);
    }

    #[test]
    fn tapered_organic_lock_sweep_handles_non_linear_bulge_and_tip() {
        let diamond = vec![(0.05, 0.0), (0.0, 0.03), (-0.05, 0.0), (0.0, -0.025)];
        let path: Vec<Vec3> = (0..10)
            .map(|i| {
                let t = i as f64 / 9.0;
                Vec3::new(0.08 * (t * PI).sin(), -0.15 * t * t, -0.5 * t)
            })
            .collect();
        let scales = [(0.0, 0.7), (0.3, 1.35), (0.75, 0.65), (1.0, 0.12)];
        let mesh = make_tapered_curve_sweep(&diamond, &path, &scales, 20.0, false, 2)
            .expect("tapered organic lock");
        let inv = MeshInvariants::compute(&mesh);
        assert!(inv.watertight);
        assert_eq!(inv.non_manifold_edges, 0);
        assert_eq!(inv.degenerate_faces, 0);
        assert!(inv.volume > 0.0);
    }
}
