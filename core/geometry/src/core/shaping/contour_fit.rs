use crate::math::Vec3;
use crate::mesh::PolyMesh;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContourSlice2View {
    pub t: f64,
    pub x_min: f64,
    pub x_max: f64,
    pub y_min: f64,
    pub y_max: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContourFitParams {
    pub strength: f64,
    pub smooth_iters: usize,
    pub preserve_sharp_deg: f64,
}

impl Default for ContourFitParams {
    fn default() -> Self {
        Self {
            strength: 1.0,
            smooth_iters: 2,
            preserve_sharp_deg: 36.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContourFitReport {
    pub vertices_moved: usize,
    pub max_x_err: f64,
    pub max_y_err: f64,
    pub mean_err: f64,
}

fn validate_and_sort_slices(slices: &[ContourSlice2View]) -> Result<Vec<ContourSlice2View>, String> {
    if slices.len() < 2 {
        return Err("[CHECK] contour_fit requires at least 2 slices".into());
    }
    let mut out: Vec<ContourSlice2View> = slices.to_vec();
    for (idx, s) in out.iter().enumerate() {
        if !s.t.is_finite()
            || !s.x_min.is_finite()
            || !s.x_max.is_finite()
            || !s.y_min.is_finite()
            || !s.y_max.is_finite()
        {
            return Err(format!("[CHECK] contour_fit slice {idx} contains non-finite values"));
        }
        if s.t < 0.0 || s.t > 1.0 {
            return Err(format!("[CHECK] contour_fit slice {idx} t={} out of [0, 1]", s.t));
        }
        if s.x_max <= s.x_min + 1e-6 || s.y_max <= s.y_min + 1e-6 {
            return Err(format!(
                "[CHECK] contour_fit slice {idx} must have x_max > x_min and y_max > y_min"
            ));
        }
    }
    out.sort_by(|a, b| a.t.total_cmp(&b.t));
    Ok(out)
}

fn catmull_rom_clamped(p0: f64, p1: f64, p2: f64, p3: f64, u: f64) -> f64 {
    let u2 = u * u;
    let u3 = u2 * u;
    let val = 0.5
        * ((2.0 * p1)
            + (-p0 + p2) * u
            + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * u2
            + (-p0 + 3.0 * p1 - 3.0 * p2 + p3) * u3);
    let lo = p1.min(p2);
    let hi = p1.max(p2);
    let pad = (hi - lo) * 0.15;
    val.clamp(lo - pad, hi + pad)
}

fn sample_contour_slices(slices: &[ContourSlice2View], t: f64) -> (f64, f64, f64, f64) {
    let n = slices.len();
    if t <= slices[0].t {
        let s = slices[0];
        return (s.x_min, s.x_max, s.y_min, s.y_max);
    }
    if t >= slices[n - 1].t {
        let s = slices[n - 1];
        return (s.x_min, s.x_max, s.y_min, s.y_max);
    }
    let mut i = 0usize;
    while i + 1 < n && slices[i + 1].t < t {
        i += 1;
    }
    let i0 = i.saturating_sub(1);
    let i1 = i;
    let i2 = (i + 1).min(n - 1);
    let i3 = (i + 2).min(n - 1);
    let dt = (slices[i2].t - slices[i1].t).max(1e-6);
    let u = ((t - slices[i1].t) / dt).clamp(0.0, 1.0);
    let x0 = catmull_rom_clamped(slices[i0].x_min, slices[i1].x_min, slices[i2].x_min, slices[i3].x_min, u);
    let x1 = catmull_rom_clamped(slices[i0].x_max, slices[i1].x_max, slices[i2].x_max, slices[i3].x_max, u);
    let y0 = catmull_rom_clamped(slices[i0].y_min, slices[i1].y_min, slices[i2].y_min, slices[i3].y_min, u);
    let y1 = catmull_rom_clamped(slices[i0].y_max, slices[i1].y_max, slices[i2].y_max, slices[i3].y_max, u);
    (x0, x1.max(x0 + 1e-4), y0, y1.max(y0 + 1e-4))
}

fn measure_mesh_envelope(mesh: &PolyMesh, z_min: f64, span_z: f64, bins: usize) -> Vec<(f64, f64, f64, f64)> {
    let mut env = vec![(f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY); bins];
    let half_band = 1.15 / (bins.saturating_sub(1).max(1) as f64);
    for (b, slot) in env.iter_mut().enumerate() {
        let bt = b as f64 / (bins.saturating_sub(1).max(1) as f64);
        for v in &mesh.verts {
            let vt = ((v.z - z_min) / span_z).clamp(0.0, 1.0);
            if (vt - bt).abs() <= half_band {
                slot.0 = slot.0.min(v.x);
                slot.1 = slot.1.max(v.x);
                slot.2 = slot.2.min(v.y);
                slot.3 = slot.3.max(v.y);
            }
        }
    }
    let mut gx0 = f64::INFINITY;
    let mut gx1 = f64::NEG_INFINITY;
    let mut gy0 = f64::INFINITY;
    let mut gy1 = f64::NEG_INFINITY;
    for v in &mesh.verts {
        gx0 = gx0.min(v.x);
        gx1 = gx1.max(v.x);
        gy0 = gy0.min(v.y);
        gy1 = gy1.max(v.y);
    }
    for slot in &mut env {
        if !slot.0.is_finite() || slot.1 <= slot.0 + 1e-6 {
            slot.0 = gx0;
            slot.1 = gx1.max(gx0 + 1e-4);
        }
        if !slot.2.is_finite() || slot.3 <= slot.2 + 1e-6 {
            slot.2 = gy0;
            slot.3 = gy1.max(gy0 + 1e-4);
        }
    }
    for _ in 0..2 {
        let prev = env.clone();
        for b in 1..(bins.saturating_sub(1)) {
            env[b].0 = 0.25 * prev[b - 1].0 + 0.5 * prev[b].0 + 0.25 * prev[b + 1].0;
            env[b].1 = 0.25 * prev[b - 1].1 + 0.5 * prev[b].1 + 0.25 * prev[b + 1].1;
            env[b].2 = 0.25 * prev[b - 1].2 + 0.5 * prev[b].2 + 0.25 * prev[b + 1].2;
            env[b].3 = 0.25 * prev[b - 1].3 + 0.5 * prev[b].3 + 0.25 * prev[b + 1].3;
        }
    }
    env
}

fn sample_envelope(env: &[(f64, f64, f64, f64)], t: f64) -> (f64, f64, f64, f64) {
    let n = env.len();
    let f = t.clamp(0.0, 1.0) * (n.saturating_sub(1) as f64);
    let i0 = (f.floor() as usize).min(n.saturating_sub(1));
    let i1 = (i0 + 1).min(n.saturating_sub(1));
    let u = f - i0 as f64;
    let a = env[i0];
    let b = env[i1];
    (
        a.0 + (b.0 - a.0) * u,
        a.1 + (b.1 - a.1) * u,
        a.2 + (b.2 - a.2) * u,
        a.3 + (b.3 - a.3) * u,
    )
}

pub fn sharp_preserving_taubin_fair(mesh: &mut PolyMesh, iterations: usize, crease_deg: f64) {
    if iterations == 0 || mesh.verts.len() < 4 || mesh.faces.is_empty() {
        return;
    }
    let nv = mesh.verts.len();
    let mut neighbors: Vec<HashSet<usize>> = vec![HashSet::new(); nv];
    let mut edge_faces: HashMap<(usize, usize), Vec<usize>> = HashMap::new();
    let mut face_normals: Vec<Vec3> = Vec::with_capacity(mesh.faces.len());

    for (fi, face) in mesh.faces.iter().enumerate() {
        let n = face.verts.len();
        let fnrm = if n >= 3 {
            let p0 = mesh.verts[face.verts[0]];
            let p1 = mesh.verts[face.verts[1]];
            let p2 = mesh.verts[face.verts[2]];
            (p1 - p0).cross(p2 - p0).normalized()
        } else {
            Vec3::Z
        };
        face_normals.push(fnrm);
        for k in 0..n {
            let a = face.verts[k];
            let b = face.verts[(k + 1) % n];
            if a < nv && b < nv && a != b {
                neighbors[a].insert(b);
                neighbors[b].insert(a);
                let key = if a < b { (a, b) } else { (b, a) };
                edge_faces.entry(key).or_default().push(fi);
            }
        }
    }

    let cos_thresh = crease_deg.clamp(5.0, 175.0).to_radians().cos();
    let mut mobility = vec![1.0_f64; nv];
    let mut vert_faces: Vec<Vec<usize>> = vec![Vec::new(); nv];
    for (fi, face) in mesh.faces.iter().enumerate() {
        for &v in &face.verts {
            if v < nv {
                vert_faces[v].push(fi);
            }
        }
    }

    for (&(a, b), flist) in &edge_faces {
        if flist.len() != 2 {
            mobility[a] = 0.0;
            mobility[b] = 0.0;
        } else {
            let d = face_normals[flist[0]].dot(face_normals[flist[1]]);
            if d < cos_thresh {
                mobility[a] = mobility[a].min(0.06);
                mobility[b] = mobility[b].min(0.06);
            }
        }
    }
    for v in 0..nv {
        let fl = &vert_faces[v];
        if fl.len() >= 3 && mobility[v] > 0.1 {
            let mut avg = Vec3::ZERO;
            for &fi in fl {
                avg = avg + face_normals[fi];
            }
            let avg_n = avg.normalized();
            let mut min_dot = 1.0_f64;
            for &fi in fl {
                min_dot = min_dot.min(face_normals[fi].dot(avg_n));
            }
            if min_dot < cos_thresh {
                mobility[v] = mobility[v].min(0.06);
            }
        }
    }

    let adj: Vec<Vec<usize>> = neighbors.into_iter().map(|s| s.into_iter().collect()).collect();
    let step_pair = [0.34_f64, -0.36_f64];
    let mut next = vec![Vec3::ZERO; nv];

    for _ in 0..iterations {
        for &weight in &step_pair {
            for i in 0..nv {
                let nb = &adj[i];
                if nb.is_empty() || mobility[i] <= 1e-6 {
                    next[i] = mesh.verts[i];
                    continue;
                }
                let mut sum = Vec3::ZERO;
                for &j in nb {
                    sum = sum + mesh.verts[j];
                }
                let mean = sum * (1.0 / nb.len() as f64);
                let delta = mean - mesh.verts[i];
                next[i] = mesh.verts[i] + delta * (weight * mobility[i]);
            }
            mesh.verts.copy_from_slice(&next);
        }
    }
}

pub fn fit_mesh_to_two_view_contours(
    mesh: &mut PolyMesh,
    slices: &[ContourSlice2View],
    params: &ContourFitParams,
) -> Result<ContourFitReport, String> {
    if mesh.verts.is_empty() || mesh.faces.is_empty() {
        return Err("[CHECK] contour_fit: empty PolyMesh".into());
    }
    let sorted = validate_and_sort_slices(slices)?;
    let strength = params.strength.clamp(0.0, 1.0);
    let mut z_min = f64::INFINITY;
    let mut z_max = f64::NEG_INFINITY;
    for v in &mesh.verts {
        z_min = z_min.min(v.z);
        z_max = z_max.max(v.z);
    }
    let span_z = (z_max - z_min).max(1e-6);
    let env = measure_mesh_envelope(mesh, z_min, span_z, 32);

    let mut moved = 0usize;
    for v in &mut mesh.verts {
        let t = ((v.z - z_min) / span_z).clamp(0.0, 1.0);
        let (cx0, cx1, cy0, cy1) = sample_envelope(&env, t);
        let (tx0, tx1, ty0, ty1) = sample_contour_slices(&sorted, t);
        let cspan_x = (cx1 - cx0).max(1e-5);
        let cspan_y = (cy1 - cy0).max(1e-5);
        let ux = ((v.x - cx0) / cspan_x).clamp(0.0, 1.0);
        let uy = ((v.y - cy0) / cspan_y).clamp(0.0, 1.0);
        let nx = tx0 + ux * (tx1 - tx0);
        let ny = ty0 + uy * (ty1 - ty0);
        let dx = strength * (nx - v.x);
        let dy = strength * (ny - v.y);
        if dx.abs() + dy.abs() > 1e-9 {
            moved += 1;
        }
        v.x += dx;
        v.y += dy;
    }

    if params.smooth_iters > 0 {
        sharp_preserving_taubin_fair(mesh, params.smooth_iters, params.preserve_sharp_deg);
    }

    let post_env = measure_mesh_envelope(mesh, z_min, span_z, 32);
    let mut max_x_err = 0.0_f64;
    let mut max_y_err = 0.0_f64;
    let mut err_sum = 0.0_f64;
    let mut count = 0usize;
    for s in &sorted {
        if s.t < 0.08 || s.t > 0.92 {
            continue;
        }
        let (px0, px1, py0, py1) = sample_envelope(&post_env, s.t);
        let ex = (px0 - s.x_min).abs().max((px1 - s.x_max).abs());
        let ey = (py0 - s.y_min).abs().max((py1 - s.y_max).abs());
        max_x_err = max_x_err.max(ex);
        max_y_err = max_y_err.max(ey);
        err_sum += 0.5 * (ex + ey);
        count += 1;
    }
    let mean_err = if count > 0 { err_sum / count as f64 } else { 0.0 };
    Ok(ContourFitReport {
        vertices_moved: moved,
        max_x_err,
        max_y_err,
        mean_err,
    })
}

pub fn build_two_view_contour_loft(
    slices: &[ContourSlice2View],
    z_min: f64,
    z_max: f64,
    radial_segs: usize,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if !z_min.is_finite() || !z_max.is_finite() || z_max <= z_min + 1e-6 {
        return Err("[CHECK] build_two_view_contour_loft: z_max must exceed z_min".into());
    }
    let sorted = validate_and_sort_slices(slices)?;
    let segs = radial_segs.clamp(8, 96);
    let rings = (sorted.len() * 3).clamp(12, 48);
    let mut mesh = PolyMesh::new();

    let (bx0, bx1, by0, by1) = sample_contour_slices(&sorted, 0.0);
    let bot_pole = mesh.add_vert(Vec3::new(0.5 * (bx0 + bx1), 0.5 * (by0 + by1), z_min));

    let mut ring_starts = Vec::with_capacity(rings);
    for r in 0..rings {
        let frac = (r as f64 + 0.5) / rings as f64;
        let z = z_min + frac * (z_max - z_min);
        let (x0, x1, y0, y1) = sample_contour_slices(&sorted, frac);
        let cx = 0.5 * (x0 + x1);
        let cy = 0.5 * (y0 + y1);
        let rx = 0.5 * (x1 - x0);
        let ry = 0.5 * (y1 - y0);
        let start = mesh.verts.len();
        ring_starts.push(start);
        for s in 0..segs {
            let ang = 2.0 * std::f64::consts::PI * (s as f64) / (segs as f64);
            mesh.add_vert(Vec3::new(cx + rx * ang.cos(), cy + ry * ang.sin(), z));
        }
    }

    let (tx0, tx1, ty0, ty1) = sample_contour_slices(&sorted, 1.0);
    let top_pole = mesh.add_vert(Vec3::new(0.5 * (tx0 + tx1), 0.5 * (ty0 + ty1), z_max));

    let first = ring_starts[0];
    for s in 0..segs {
        let s_next = (s + 1) % segs;
        mesh.add_face([bot_pole, first + s_next, first + s].as_slice(), op_id, None);
    }
    for r in 0..(rings - 1) {
        let r0 = ring_starts[r];
        let r1 = ring_starts[r + 1];
        for s in 0..segs {
            let s_next = (s + 1) % segs;
            mesh.add_face([r0 + s, r0 + s_next, r1 + s_next, r1 + s], op_id, None);
        }
    }
    let last = ring_starts[rings - 1];
    for s in 0..segs {
        let s_next = (s + 1) % segs;
        mesh.add_face([last + s, last + s_next, top_pole].as_slice(), op_id, None);
    }
    mesh.ensure_outward_winding();
    Ok(mesh)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::model::primitives::{make_cone, make_sphere};

    fn is_closed_manifold(mesh: &PolyMesh) -> bool {
        let mut counts: HashMap<(usize, usize), usize> = HashMap::new();
        for f in &mesh.faces {
            let n = f.verts.len();
            for k in 0..n {
                let a = f.verts[k];
                let b = f.verts[(k + 1) % n];
                let key = if a < b { (a, b) } else { (b, a) };
                *counts.entry(key).or_insert(0) += 1;
            }
        }
        !counts.is_empty() && counts.values().all(|&c| c == 2)
    }

    #[test]
    fn two_view_contour_fit_matches_asymmetric_front_and_side_silhouettes() {
        let mut mesh = make_sphere(0.10, 28, 20, 1);
        let slices = vec![
            ContourSlice2View { t: 0.00, x_min: -0.055, x_max: 0.055, y_min: -0.050, y_max: 0.055 },
            ContourSlice2View { t: 0.25, x_min: -0.105, x_max: 0.105, y_min: -0.095, y_max: 0.088 },
            ContourSlice2View { t: 0.50, x_min: -0.112, x_max: 0.112, y_min: -0.118, y_max: 0.095 },
            ContourSlice2View { t: 0.75, x_min: -0.096, x_max: 0.096, y_min: -0.088, y_max: 0.108 },
            ContourSlice2View { t: 1.00, x_min: -0.032, x_max: 0.032, y_min: -0.030, y_max: 0.042 },
        ];
        let rep = fit_mesh_to_two_view_contours(&mut mesh, &slices, &ContourFitParams::default())
            .expect("contour fit");
        assert!(rep.vertices_moved > 100);
        assert!(rep.max_x_err < 0.015, "max_x_err too large: {}", rep.max_x_err);
        assert!(rep.max_y_err < 0.018, "max_y_err too large: {}", rep.max_y_err);
        assert!(is_closed_manifold(&mesh));
        assert!(mesh.signed_volume() > 0.0);
    }

    #[test]
    fn sharp_preserving_taubin_fair_retains_pointed_tip_while_smoothing_body() {
        let mut cone = make_cone(0.10, 0.0, 0.25, 20, 1);
        let tip_idx = cone
            .verts
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.z.total_cmp(&b.1.z))
            .map(|(i, _)| i)
            .expect("tip vertex");
        let tip_z_before = cone.verts[tip_idx].z;
        sharp_preserving_taubin_fair(&mut cone, 4, 30.0);
        let tip_z_after = cone.verts[tip_idx].z;
        assert!(
            tip_z_after > tip_z_before * 0.92,
            "sharp tip should stay crisp: before={tip_z_before}, after={tip_z_after}"
        );
    }

    #[test]
    fn build_two_view_contour_loft_creates_watertight_asymmetric_mesh() {
        let slices = vec![
            ContourSlice2View { t: 0.00, x_min: -0.08, x_max: 0.08, y_min: -0.06, y_max: 0.10 },
            ContourSlice2View { t: 0.45, x_min: -0.14, x_max: 0.14, y_min: -0.12, y_max: 0.15 },
            ContourSlice2View { t: 0.80, x_min: -0.10, x_max: 0.10, y_min: -0.08, y_max: 0.14 },
            ContourSlice2View { t: 1.00, x_min: -0.03, x_max: 0.03, y_min: -0.02, y_max: 0.04 },
        ];
        let mesh = build_two_view_contour_loft(&slices, 1.0, 1.18, 24, 9).expect("loft");
        assert!(is_closed_manifold(&mesh));
        assert!(mesh.signed_volume() > 0.0);
        let bb = mesh.aabb();
        assert!((bb.min.z - 1.0).abs() < 1e-4);
        assert!((bb.max.z - 1.18).abs() < 1e-4);
        assert!(bb.max.y > bb.min.y.abs(), "asymmetric +Y slouch must be preserved");
    }
}
