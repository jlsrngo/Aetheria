//! Vertex-displacement modifiers (screw, cast, smooth, wave, hook, displace, warp, mask).
use crate::core::math::Vec3;
use crate::core::repair::repair_topology;
use crate::core::PolyMesh;
use smallvec::smallvec;

use std::collections::BTreeSet;

use super::types::HookFalloff;

use super::helpers::{
    axis_unit, cotangent_weight, laplacian_positions, local_vertex_normals, rotate_about_axis,
    solve_dense_system,
};

pub(crate) fn apply_screw(
    mesh: &PolyMesh,
    axis: char,
    angle_deg: f64,
    steps: usize,
    screw_offset: f64,
    merge_vertices: bool,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if mesh.verts.is_empty() || mesh.faces.is_empty() {
        return Err("[CHECK] screw modifier needs a non-empty mesh".into());
    }
    if !angle_deg.is_finite() || !screw_offset.is_finite() {
        return Err("[CHECK] screw angle/offset must be finite".into());
    }
    // Audit A5: steps were silently clamped to 1..256; validate instead.
    if steps == 0 {
        return Err("[CHECK] screw steps must be at least 1".into());
    }
    if steps > 256 {
        return Err(format!("[CHECK] screw steps {steps} exceeds maximum 256"));
    }
    let axis = axis_unit(axis)?;
    let total_angle = angle_deg.to_radians();
    let total_advance = screw_offset * (angle_deg / 360.0);
    let full_turn = {
        let m = angle_deg.rem_euclid(360.0);
        m < 1e-9 || m > 360.0 - 1e-9
    };
    // Exact seam splice for full-turn merges (no tolerance repair):
    // the final ring reuses the first ring's vertices directly.
    let seam_splice = merge_vertices && full_turn && screw_offset == 0.0;
    // Unique undirected edges with first-incident face corner data
    // (audit A5: walls were emitted per face-edge, duplicating shared
    // edges as coincident wall pairs).
    let mut edge_list: Vec<((usize, usize), usize, usize, usize)> = Vec::new();
    let mut seen: BTreeSet<(usize, usize)> = BTreeSet::new();
    for (fi, face) in mesh.faces.iter().enumerate() {
        let m = face.verts.len();
        if m < 2 {
            continue;
        }
        let edge_count = if m == 2 { 1 } else { m };
        for i in 0..edge_count {
            let a = face.verts[i];
            let b = face.verts[(i + 1) % m];
            if a == b {
                continue;
            }
            let key = if a < b { (a, b) } else { (b, a) };
            if seen.insert(key) {
                edge_list.push(((a, b), fi, i, (i + 1) % m));
            }
        }
    }
    let n = mesh.verts.len();
    let ring_count = if seam_splice { steps } else { steps + 1 };
    let mut out = PolyMesh::new();
    out.materials = mesh.materials.clone();
    out.surfaces = mesh.surfaces.clone();
    out.smooth_angle_deg = mesh.smooth_angle_deg;
    out.weighted_normals = mesh.weighted_normals;
    out.pivot = mesh.pivot;
    // Audit AC-N3/A5: carry aligned named UV layers onto screw walls
    // with an entry per emitted wall (empty when the source is misaligned).
    out.uv_layers = mesh
        .uv_layers
        .iter()
        .filter(|(_, l)| l.len() == mesh.faces.len())
        .map(|(name, _)| (name.clone(), Vec::new()))
        .collect();
    out.active_uv_layer = mesh.active_uv_layer.clone();
    out.color_layers = mesh
        .color_layers
        .iter()
        .filter(|(_, l)| l.len() == mesh.faces.len())
        .map(|(name, _)| (name.clone(), Vec::new()))
        .collect();
    out.active_color_layer = mesh.active_color_layer.clone();
    let vn_aligned = mesh.vertex_normals.len() == n;
    let skin_aligned = mesh.skin_vertices.len() == n;
    for s in 0..ring_count {
        let frac = s as f64 / steps as f64;
        let angle = total_angle * frac;
        let shift = axis * (total_advance * frac);
        for (vi, v) in mesh.verts.iter().enumerate() {
            out.verts.push(rotate_about_axis(*v, axis, angle) + shift);
            if vn_aligned {
                out.vertex_normals
                    .push(rotate_about_axis(mesh.vertex_normals[vi], axis, angle));
            }
            if skin_aligned {
                out.skin_vertices.push(mesh.skin_vertices[vi].clone());
            }
        }
    }
    let at = |step: usize, vi: usize| -> usize {
        if seam_splice && step == steps {
            vi
        } else {
            step * n + vi
        }
    };
    for step in 0..steps {
        let angle0 = total_angle * step as f64 / steps as f64;
        let angle1 = total_angle * (step + 1) as f64 / steps as f64;
        for &((a, b), fi, pa, pb) in &edge_list {
            let face = &mesh.faces[fi];
            let m = face.verts.len();
            let mut wall = face.clone();
            wall.verts = smallvec![at(step, a), at(step + 1, a), at(step + 1, b), at(step, b)];
            wall.op_id = op_id;
            if face.uvs.len() == m {
                wall.uvs = vec![face.uvs[pa], face.uvs[pa], face.uvs[pb], face.uvs[pb]];
            } else {
                wall.uvs.clear();
            }
            if face.colors.len() == m {
                wall.colors = vec![
                    face.colors[pa],
                    face.colors[pa],
                    face.colors[pb],
                    face.colors[pb],
                ];
            } else {
                wall.colors.clear();
            }
            if face.corner_normals.len() == m {
                let (na, nb) = (face.corner_normals[pa], face.corner_normals[pb]);
                wall.corner_normals = vec![
                    rotate_about_axis(na, axis, angle0),
                    rotate_about_axis(na, axis, angle1),
                    rotate_about_axis(nb, axis, angle1),
                    rotate_about_axis(nb, axis, angle0),
                ];
            } else {
                wall.corner_normals.clear();
            }
            for (name, layer) in &mesh.uv_layers {
                let entry = if layer.len() == mesh.faces.len() && layer[fi].len() == m {
                    let src = &layer[fi];
                    vec![src[pa], src[pa], src[pb], src[pb]]
                } else {
                    Vec::new()
                };
                if let Some(out_layer) = out.uv_layers.get_mut(name) {
                    out_layer.push(entry);
                }
            }
            for (name, layer) in &mesh.color_layers {
                let entry = if layer.len() == mesh.faces.len() && layer[fi].len() == m {
                    let src = &layer[fi];
                    vec![src[pa], src[pa], src[pb], src[pb]]
                } else {
                    Vec::new()
                };
                if let Some(out_layer) = out.color_layers.get_mut(name) {
                    out_layer.push(entry);
                }
            }
            out.faces.push(wall);
        }
    }
    if merge_vertices && !seam_splice {
        let (repaired, _rep) = repair_topology(&out, 1e-4, 0.02, true, op_id);
        Ok(repaired)
    } else {
        Ok(out)
    }
}

pub(crate) fn apply_cast(
    mesh: &PolyMesh,
    factor: f64,
    radius: f64,
    use_x: bool,
    use_y: bool,
    use_z: bool,
) -> PolyMesh {
    let mut out = mesh.clone();
    if mesh.verts.is_empty() {
        return out;
    }
    let centroid =
        mesh.verts.iter().fold(Vec3::ZERO, |acc, v| acc + *v) * (1.0 / mesh.verts.len() as f64);
    let sphere_r = if radius > 0.0 && radius.is_finite() {
        radius
    } else {
        mesh.verts
            .iter()
            .map(|v| (*v - centroid).len())
            .fold(0.0f64, f64::max)
    };
    let f = factor.clamp(-1.0, 1.0);
    for v in out.verts.iter_mut() {
        let rel = *v - centroid;
        let len = rel.len();
        if len <= 1e-12 || (radius > 0.0 && radius.is_finite() && len > radius) {
            continue;
        }
        let target = centroid + rel * (sphere_r / len);
        if use_x {
            v.x += (target.x - v.x) * f;
        }
        if use_y {
            v.y += (target.y - v.y) * f;
        }
        if use_z {
            v.z += (target.z - v.z) * f;
        }
    }
    out
}

pub(crate) fn apply_smooth(mesh: &PolyMesh, factor: f64, iterations: usize) -> PolyMesh {
    let mut out = mesh.clone();
    out.verts = laplacian_positions(mesh, factor, iterations);
    out
}

/// Orthonormal tangent basis at one face corner (one `BMLoop`), following
/// Blender `calc_tangent_loop` in `MOD_correctivesmooth.cc`: columns are
/// `normalize(prev_dir + next_dir)`, `normalize(cross) x col0`, and
/// `normalize(prev_dir x next_dir)`. `weight` is the corner angle; invalid
/// (near-parallel or degenerate) corners get the identity basis, weight 0.
#[derive(Clone, Copy)]
struct TangentBasis {
    cols: [Vec3; 3],
    weight: f64,
}

fn tangent_basis(prev_dir: Vec3, next_dir: Vec3) -> TangentBasis {
    let invalid = TangentBasis {
        cols: [Vec3::X, Vec3::Y, Vec3::Z],
        weight: 0.0,
    };
    let prev_len = prev_dir.len();
    let next_len = next_dir.len();
    if prev_len <= 1e-12 || next_len <= 1e-12 {
        return invalid;
    }
    let prev = prev_dir * (1.0 / prev_len);
    let next = next_dir * (1.0 / next_len);
    // Blender rejects directions equal within `FLT_EPSILON * 10` per component.
    let eps = f32::EPSILON as f64 * 10.0;
    if (prev.x - next.x).abs() < eps
        && (prev.y - next.y).abs() < eps
        && (prev.z - next.z).abs() < eps
    {
        return invalid;
    }
    let b2_raw = prev.cross(next);
    let b2_len = b2_raw.len();
    if b2_len <= 1e-12 {
        // Straight-through corner (opposite dirs): Blender's basis degenerates
        // here; contribute nothing instead.
        return invalid;
    }
    let b2 = b2_raw * (1.0 / b2_len);
    let b0_raw = prev + next;
    let b0_len = b0_raw.len();
    if b0_len <= 1e-12 {
        return invalid;
    }
    let b0 = b0_raw * (1.0 / b0_len);
    let b1_raw = b2.cross(b0);
    let b1_len = b1_raw.len();
    if b1_len <= 1e-12 {
        return invalid;
    }
    let b1 = b1_raw * (1.0 / b1_len);
    TangentBasis {
        cols: [b0, b1, b2],
        weight: prev.dot(next).clamp(-1.0, 1.0).acos(),
    }
}

fn loop_tangent_bases(positions: &[Vec3], mesh: &PolyMesh) -> Vec<TangentBasis> {
    let mut bases = Vec::with_capacity(mesh.faces.iter().map(|f| f.verts.len()).sum());
    for face in &mesh.faces {
        let m = face.verts.len();
        for i in 0..m {
            let curr = face.verts[i];
            let prev = face.verts[(i + m - 1) % m];
            let next = face.verts[(i + 1) % m];
            bases.push(tangent_basis(
                positions[prev] - positions[curr],
                positions[next] - positions[curr],
            ));
        }
    }
    bases
}

fn corrective_edges(mesh: &PolyMesh, vert_count: usize) -> Vec<(usize, usize)> {
    let mut edges = BTreeSet::new();
    for face in &mesh.faces {
        let m = face.verts.len();
        for i in 0..m {
            let a = face.verts[i];
            let b = face.verts[(i + 1) % m];
            if a != b && a < vert_count && b < vert_count {
                edges.insert(if a < b { (a, b) } else { (b, a) });
            }
        }
    }
    edges.into_iter().collect()
}

/// Matrix-free preconditioned conjugate-gradient solve of the LaplacianDeform
/// normal equations `(LᵀL + D) x = rhs` (audit B3), where `D` is the unit
/// diagonal on `extra_diag` vertices (anchors / isolated). Jacobi
/// preconditioner from `diag(LᵀL) + D`; warm-started at the deformed input
/// positions. Returns `None` on breakdown/non-convergence (caller reports
/// the system as singular, matching the dense path's contract).
fn pcg_solve_laplacian_normal(
    lap_rows: &[Vec<(usize, f64)>],
    extra_diag: &[bool],
    rhs: &[[f64; 3]],
    x0: &[Vec3],
) -> Option<Vec<Vec3>> {
    let nv = rhs.len();
    if nv == 0 || lap_rows.len() != nv || extra_diag.len() != nv || x0.len() != nv {
        return None;
    }
    // Jacobi diagonal of LᵀL (+1 where extra_diag).
    let mut diag = vec![0.0f64; nv];
    for row in lap_rows {
        for &(i, li) in row {
            diag[i] += li * li;
        }
    }
    for i in 0..nv {
        if extra_diag[i] {
            diag[i] += 1.0;
        }
        if diag[i] <= 0.0 || !diag[i].is_finite() {
            diag[i] = 1.0;
        }
    }
    let matvec = |x: &[f64], out: &mut [f64]| {
        // t = L x
        let mut t = vec![0.0f64; nv];
        for (r, row) in lap_rows.iter().enumerate() {
            let mut s = 0.0;
            for &(i, li) in row {
                s += li * x[i];
            }
            t[r] = s;
        }
        // out = Lᵀ t (+ x on extra_diag)
        out.iter_mut().for_each(|v| *v = 0.0);
        for (r, row) in lap_rows.iter().enumerate() {
            for &(i, li) in row {
                out[i] += li * t[r];
            }
        }
        for i in 0..nv {
            if extra_diag[i] {
                out[i] += x[i];
            }
        }
    };
    let max_iter = (4 * nv).clamp(2000, 30_000);
    let mut solution = vec![Vec3::ZERO; nv];
    for c in 0..3 {
        let b: Vec<f64> = rhs.iter().map(|r| r[c]).collect();
        let bnorm = b.iter().map(|v| v * v).sum::<f64>().sqrt().max(1.0);
        let tol = 1e-10 * bnorm;
        let mut x: Vec<f64> = x0.iter().map(|p| [p.x, p.y, p.z][c]).collect();
        let mut ax = vec![0.0f64; nv];
        matvec(&x, &mut ax);
        let mut r: Vec<f64> = b.iter().zip(&ax).map(|(bi, ai)| bi - ai).collect();
        let rnorm = |r: &[f64]| r.iter().map(|v| v * v).sum::<f64>().sqrt();
        if rnorm(&r) > tol {
            let mut z: Vec<f64> = r.iter().zip(&diag).map(|(ri, di)| ri / di).collect();
            let mut p = z.clone();
            let mut rz: f64 = r.iter().zip(&z).map(|(ri, zi)| ri * zi).sum();
            let mut converged = false;
            for _ in 0..max_iter {
                let mut ap = vec![0.0f64; nv];
                matvec(&p, &mut ap);
                let pap: f64 = p.iter().zip(&ap).map(|(pi, ai)| pi * ai).sum();
                if !(pap > 0.0) || !pap.is_finite() {
                    break;
                }
                let alpha = rz / pap;
                for i in 0..nv {
                    x[i] += alpha * p[i];
                    r[i] -= alpha * ap[i];
                }
                if rnorm(&r) <= tol {
                    converged = true;
                    break;
                }
                for i in 0..nv {
                    z[i] = r[i] / diag[i];
                }
                let rz_new: f64 = r.iter().zip(&z).map(|(ri, zi)| ri * zi).sum();
                if !(rz_new > 0.0) || !rz_new.is_finite() {
                    break;
                }
                let beta = rz_new / rz;
                for i in 0..nv {
                    p[i] = z[i] + beta * p[i];
                }
                rz = rz_new;
            }
            if !converged {
                return None;
            }
        }
        for i in 0..nv {
            match c {
                0 => solution[i].x = x[i],
                1 => solution[i].y = x[i],
                _ => solution[i].z = x[i],
            }
        }
    }
    Some(solution)
}

/// Anchored Laplacian deform (Blender `MOD_laplaciandeform`, kernel parity K12):
/// solve `L x = delta_rotated(rest)` in the least-squares sense with anchor
/// rows pinning `anchors` to their positions in the deformed input `mesh`,
/// where `L` is the cotangent Laplacian of the rest shape (`rest`) and
/// `delta` its differential coordinates. `iterations` extra solves re-rotate
/// the differential coordinates into the current solution's local frames
/// (Blender `rotateDifferentialCoordinates`, `repeat` default 1).
/// Solver (audit B3): meshes up to 1200 vertices keep the exact dense
/// normal-equations path; larger meshes use a matrix-free preconditioned
/// conjugate-gradient solve of the same normal equations (no vertex cap).
pub(crate) fn apply_laplacian_deform(
    mesh: &PolyMesh,
    rest: &[Vec3],
    anchors: &[usize],
    iterations: usize,
) -> Result<PolyMesh, String> {
    let nv = mesh.verts.len();
    if rest.len() != nv {
        return Err(format!(
            "[CHECK] LaplacianDeform rest vertex count mismatch: {} rest vs {nv} deformed",
            rest.len()
        ));
    }
    if rest.iter().any(|p| !p.is_finite()) {
        return Err("[CHECK] LaplacianDeform rest positions must be finite".into());
    }
    if anchors.is_empty() {
        return Err("[CHECK] LaplacianDeform needs at least one anchor vertex".into());
    }
    let mut anchor_set: Vec<usize> = anchors.to_vec();
    anchor_set.sort_unstable();
    anchor_set.dedup();
    for &a in &anchor_set {
        if a >= nv {
            return Err(format!("[CHECK] LaplacianDeform anchor index {a} out of range"));
        }
    }
    // Audit B3: no vertex cap — >1200 vertices take the PCG path below.
    let mut out = mesh.clone();
    if nv == 0 {
        return Ok(out);
    }

    // Fan triangles over the rest topology.
    let mut tris: Vec<[usize; 3]> = Vec::new();
    for face in &mesh.faces {
        let m = face.verts.len();
        if m < 3 {
            continue;
        }
        for i in 1..m - 1 {
            tris.push([face.verts[0], face.verts[i], face.verts[i + 1]]);
        }
    }

    // Cotangent Laplacian L (sparse rows, audit B3: no dense nv×nv matrix) and
    // differential coordinates delta on the rest shape. Contributions are
    // accumulated in triangle order per entry, identical to the old dense build.
    let mut lap_acc: Vec<std::collections::BTreeMap<usize, f64>> = vec![std::collections::BTreeMap::new(); nv];
    let mut delta = vec![Vec3::ZERO; nv];
    let mut no_acc = vec![Vec3::ZERO; nv];
    let mut ring: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); nv];
    for tri in &tris {
        let (a, b, c) = (rest[tri[0]], rest[tri[1]], rest[tri[2]]);
        let tn = (b - a).cross(c - a).normalized();
        if tn.len_sq() > 1e-24 {
            for &vi in tri {
                no_acc[vi] += tn;
            }
        }
        for j in 0..3 {
            let (i0, i1, i2) = (tri[j], tri[(j + 1) % 3], tri[(j + 2) % 3]);
            ring[i0].insert(i1);
            ring[i0].insert(i2);
            let w2 = cotangent_weight(rest[i2], rest[i0], rest[i1]);
            let w3 = cotangent_weight(rest[i1], rest[i2], rest[i0]);
            *lap_acc[i0].entry(i0).or_insert(0.0) += w2 + w3;
            *lap_acc[i0].entry(i1).or_insert(0.0) -= w2;
            *lap_acc[i0].entry(i2).or_insert(0.0) -= w3;
            delta[i0] += rest[i0] * (w2 + w3) - rest[i1] * w2 - rest[i2] * w3;
        }
    }
    let v_normals: Vec<Vec3> = no_acc.iter().map(|n| n.normalized()).collect();
    // Most-tangent ring neighbor per vertex (Blender `computeImplictRotations`).
    let mut unit_verts = vec![0usize; nv];
    for i in 0..nv {
        unit_verts[i] = i;
        let mut best = f64::INFINITY;
        for &nb in &ring[i] {
            let d = rest[nb] - rest[i];
            if d.len_sq() < 1e-24 {
                continue;
            }
            let m = d.normalized().dot(v_normals[i]).abs();
            if m < best {
                best = m;
                unit_verts[i] = nb;
            }
        }
    }

    // Sparse rows of L for normal-equation assembly (zero entries dropped,
    // exactly as the former dense-row filter did).
    let lap_rows: Vec<Vec<(usize, f64)>> = lap_acc
        .iter()
        .map(|row| {
            row.iter()
                .filter(|(_, &v)| v != 0.0)
                .map(|(&j, &v)| (j, v))
                .collect()
        })
        .collect();
    let is_anchor: Vec<bool> = {
        let mut flags = vec![false; nv];
        for &a in &anchor_set {
            flags[a] = true;
        }
        flags
    };
    // Extra unit diagonal (anchors + isolated-unanchored vertices pin to input).
    let extra_diag: Vec<bool> = (0..nv)
        .map(|i| is_anchor[i] || lap_rows[i].is_empty())
        .collect();
    let solve_once = |delta_rot: &[Vec3]| -> Option<Vec<Vec3>> {
        let mut rhs = vec![[0.0f64; 3]; nv];
        for (r, row) in lap_rows.iter().enumerate() {
            for &(i, li) in row {
                rhs[i][0] += li * delta_rot[r].x;
                rhs[i][1] += li * delta_rot[r].y;
                rhs[i][2] += li * delta_rot[r].z;
            }
        }
        for &a in &anchor_set {
            rhs[a][0] += mesh.verts[a].x;
            rhs[a][1] += mesh.verts[a].y;
            rhs[a][2] += mesh.verts[a].z;
        }
        // Isolated vertices (zero L row, unanchored) stay at their input position.
        for i in 0..nv {
            if extra_diag[i] && !is_anchor[i] {
                rhs[i][0] += mesh.verts[i].x;
                rhs[i][1] += mesh.verts[i].y;
                rhs[i][2] += mesh.verts[i].z;
            }
        }
        if nv > 1200 {
            // Audit B3: matrix-free PCG on the same normal equations.
            return pcg_solve_laplacian_normal(&lap_rows, &extra_diag, &rhs, &mesh.verts);
        }
        let mut mat = vec![vec![0.0f64; nv]; nv];
        for row in lap_rows.iter() {
            for &(i, li) in row {
                for &(j, lj) in row {
                    mat[i][j] += li * lj;
                }
            }
        }
        for i in 0..nv {
            if extra_diag[i] {
                mat[i][i] += 1.0;
            }
        }
        solve_dense_system(mat, rhs)
            .map(|sol| sol.iter().map(|s| Vec3::new(s[0], s[1], s[2])).collect())
    };

    let Some(mut solution) = solve_once(&delta) else {
        return Err("[CHECK] LaplacianDeform linear system is singular".into());
    };
    // Face lists per vertex for the rotation pass (audit B3: was an
    // O(nv x faces) scan per vertex per iteration; order preserved).
    let mut vert_faces: Vec<Vec<usize>> = vec![Vec::new(); nv];
    for (fi, face) in mesh.faces.iter().enumerate() {
        for &vi in &face.verts {
            if vi < nv {
                vert_faces[vi].push(fi);
            }
        }
    }
    for _ in 0..iterations {
        // Rotate differential coordinates into the current solution's frames.
        let mut rotated = delta.clone();
        for i in 0..nv {
            let ni = v_normals[i];
            let pi = rest[i];
            let pj = rest[unit_verts[i]];
            let raw = pj - pi;
            let uij = raw - ni * raw.dot(ni);
            if ni.len_sq() < 1e-24 || uij.len_sq() < 1e-24 {
                continue;
            }
            let uij = uij.normalized();
            let e2 = ni.cross(uij);
            let (alpha, beta, gamma) = (ni.dot(delta[i]), uij.dot(delta[i]), e2.dot(delta[i]));
            // Deformed frame from the current solution.
            let mut ni2 = Vec3::ZERO;
            for &fi in &vert_faces[i] {
                let face = &mesh.faces[fi];
                let m = face.verts.len();
                for t in 1..m - 1 {
                    let (a, b, c) = (
                        solution[face.verts[0]],
                        solution[face.verts[t]],
                        solution[face.verts[t + 1]],
                    );
                    ni2 += (b - a).cross(c - a).normalized();
                }
            }
            let ni2 = ni2.normalized();
            if ni2.len_sq() < 1e-24 {
                continue;
            }
            let raw2 = solution[unit_verts[i]] - solution[i];
            let uij2_raw = raw2 - ni2 * raw2.dot(ni2);
            if uij2_raw.len_sq() < 1e-24 {
                continue;
            }
            let uij2 = uij2_raw.normalized();
            let e22 = ni2.cross(uij2);
            let rot = ni2 * alpha + uij2 * beta + e22 * gamma;
            if rot.len_sq() > f32::EPSILON as f64 {
                rotated[i] = rot;
            }
        }
        let Some(next) = solve_once(&rotated) else {
            return Err("[CHECK] LaplacianDeform linear system is singular".into());
        };
        solution = next;
    }
    out.verts = solution;
    Ok(out)
}

/// Blender `smooth_iter` (`smooth_iter__simple` / `smooth_iter__length_weight`)
/// applied to an arbitrary position array over `mesh` topology. Iterations are
/// honored exactly (0 = no smoothing), unlike the plain Smooth modifier.
fn smooth_positions(
    positions: &[Vec3],
    edges: &[(usize, usize)],
    lambda: f64,
    iterations: usize,
    length_weighted: bool,
) -> Vec<Vec3> {
    let mut pos = positions.to_vec();
    if pos.is_empty() || iterations == 0 {
        return pos;
    }
    let lam = lambda.clamp(0.0, 1.0);
    if lam == 0.0 {
        return pos;
    }
    let mut neighbors: Vec<Vec<usize>> = vec![Vec::new(); pos.len()];
    for &(a, b) in edges {
        neighbors[a].push(b);
        neighbors[b].push(a);
    }
    if length_weighted {
        let eps = f32::EPSILON as f64 * 10.0;
        for _ in 0..iterations {
            let prev = pos.clone();
            let mut delta = vec![Vec3::ZERO; pos.len()];
            let mut len_sum = vec![0.0f64; pos.len()];
            for &(a, b) in edges {
                let d = prev[b] - prev[a];
                let len = d.len();
                let weighted = d * len;
                delta[a] += weighted;
                delta[b] = delta[b] - weighted;
                len_sum[a] += len;
                len_sum[b] += len;
            }
            for i in 0..pos.len() {
                let div = len_sum[i] * neighbors[i].len() as f64;
                if div > eps {
                    pos[i] = prev[i] + delta[i] * (2.0 * lam / div);
                }
            }
        }
    } else {
        for _ in 0..iterations {
            let prev = pos.clone();
            for i in 0..pos.len() {
                if neighbors[i].is_empty() {
                    continue;
                }
                let mut avg = Vec3::ZERO;
                for &ni in &neighbors[i] {
                    avg += prev[ni];
                }
                avg = avg * (1.0 / neighbors[i].len() as f64);
                pos[i] = prev[i] + (avg - prev[i]) * lam;
            }
        }
    }
    pos
}

/// Blender CorrectiveSmooth (delta-mush, kernel parity K13) on the Aetheria
/// substrate: smooth the rest shape, store `rest - smoothed(rest)` per loop in
/// rest tangent frames (delta cache), smooth the deformed mesh, then add the
/// delta back through the deformed tangent frames, weighted by corner angle
/// per loop and scaled by `scale`. Rigid deformations are preserved exactly;
/// high-frequency artifacts are smoothed away. `rest` must align 1:1 with the
/// deformed mesh vertices, otherwise this is a `[CHECK]` error.
pub(crate) fn apply_corrective_smooth(
    mesh: &PolyMesh,
    rest: &[Vec3],
    factor: f64,
    iterations: usize,
    scale: f64,
    length_weighted: bool,
) -> Result<PolyMesh, String> {
    if !factor.is_finite() || !scale.is_finite() {
        return Err("[CHECK] CorrectiveSmooth factor/scale must be finite".into());
    }
    if rest.len() != mesh.verts.len() {
        return Err(format!(
            "[CHECK] CorrectiveSmooth rest vertex count mismatch: {} rest vs {} deformed",
            rest.len(),
            mesh.verts.len()
        ));
    }
    let mut out = mesh.clone();
    if mesh.verts.is_empty() {
        return Ok(out);
    }
    let lambda = factor.clamp(0.0, 1.0);
    let edges = corrective_edges(mesh, mesh.verts.len());
    let loop_verts: Vec<usize> = mesh
        .faces
        .iter()
        .flat_map(|f| f.verts.iter().copied())
        .collect();

    let smooth_rest = smooth_positions(rest, &edges, lambda, iterations, length_weighted);
    let rest_bases = loop_tangent_bases(&smooth_rest, mesh);
    let mut delta_cache: Vec<Vec3> = Vec::with_capacity(loop_verts.len());
    for (li, &v) in loop_verts.iter().enumerate() {
        let delta = rest[v] - smooth_rest[v];
        let b = rest_bases[li];
        delta_cache.push(Vec3::new(
            delta.dot(b.cols[0]),
            delta.dot(b.cols[1]),
            delta.dot(b.cols[2]),
        ));
    }

    let smoothed = smooth_positions(&mesh.verts, &edges, lambda, iterations, length_weighted);
    let def_bases = loop_tangent_bases(&smoothed, mesh);
    let mut weight_sum = vec![0.0f64; mesh.verts.len()];
    for (li, &v) in loop_verts.iter().enumerate() {
        weight_sum[v] += def_bases[li].weight;
    }
    let mut verts = smoothed;
    for (li, &v) in loop_verts.iter().enumerate() {
        let b = def_bases[li];
        if b.weight <= 0.0 || weight_sum[v] <= 0.0 {
            continue;
        }
        let d = delta_cache[li];
        let world = b.cols[0] * d.x + b.cols[1] * d.y + b.cols[2] * d.z;
        verts[v] += world * (b.weight / weight_sum[v] * scale);
    }
    out.verts = verts;
    Ok(out)
}

pub(crate) fn apply_wave(
    mesh: &PolyMesh,
    height: f64,
    width: f64,
    speed: f64,
    time_offset: f64,
    center: [f64; 2],
) -> Result<PolyMesh, String> {
    if !(width > 0.0 && width.is_finite())
        || !height.is_finite()
        || !speed.is_finite()
        || !time_offset.is_finite()
    {
        return Err("[CHECK] wave modifier needs finite height/speed/time and width > 0".into());
    }
    let mut out = mesh.clone();
    for v in out.verts.iter_mut() {
        let dx = v.x - center[0];
        let dy = v.y - center[1];
        let dist = (dx * dx + dy * dy).sqrt();
        v.z += height * (dist / width * std::f64::consts::TAU - time_offset * speed).sin();
    }
    Ok(out)
}

pub(crate) fn apply_hook_ex(
    mesh: &PolyMesh,
    center: [f64; 3],
    falloff_radius: f64,
    translation: [f64; 3],
    falloff: HookFalloff,
    matrix: Option<[[f64; 4]; 4]>,
    vertex_weights: Option<&[f64]>,
) -> Result<PolyMesh, String> {
    if !falloff_radius.is_finite()
        || (falloff != HookFalloff::None && falloff_radius <= 0.0)
        || (falloff == HookFalloff::None && falloff_radius < 0.0)
        || translation.iter().any(|v| !v.is_finite())
        || center.iter().any(|v| !v.is_finite())
    {
        return Err(
            "[CHECK] hook modifier needs finite center/translation and non-negative falloff_radius".into(),
        );
    }
    if let Some(mat) = matrix {
        if mat.iter().flatten().any(|x| !x.is_finite()) {
            return Err("[CHECK] hook modifier matrix must be finite".into());
        }
    }
    let c = Vec3::new(center[0], center[1], center[2]);
    let t = Vec3::new(translation[0], translation[1], translation[2]);
    let mut out = mesh.clone();
    for (i, v) in out.verts.iter_mut().enumerate() {
        let vg = vertex_weights
            .and_then(|vw| vw.get(i).copied())
            .unwrap_or(1.0)
            .clamp(0.0, 1.0);
        if vg <= 0.0 {
            continue;
        }
        let d = (*v - c).len();
        if falloff != HookFalloff::None && falloff_radius > 0.0 && d >= falloff_radius {
            continue;
        }
        // Blender MOD_hook.cc falloff curves (`f = 1 - d/radius`).
        let f = if falloff_radius > 0.0 {
            (1.0 - d / falloff_radius).clamp(0.0, 1.0)
        } else {
            1.0
        };
        let curve_w = match falloff {
            HookFalloff::None => 1.0,
            HookFalloff::Smooth => f * f * (3.0 - 2.0 * f),
            HookFalloff::Sphere => (2.0 * f - f * f).max(0.0).sqrt(),
            HookFalloff::Root => f.sqrt(),
            HookFalloff::InverseSquare => f * (2.0 - f),
            HookFalloff::Sharp => f * f,
            HookFalloff::Linear => f,
            HookFalloff::Constant => 1.0,
            HookFalloff::Cosine => {
                0.5 * (1.0 + (std::f64::consts::PI * d / falloff_radius.max(1e-12)).cos())
            }
        };
        let w = curve_w * vg;
        let goal = if let Some(mat) = matrix {
            let p = *v - c;
            let tx = mat[0][0] * p.x + mat[0][1] * p.y + mat[0][2] * p.z + mat[0][3];
            let ty = mat[1][0] * p.x + mat[1][1] * p.y + mat[1][2] * p.z + mat[1][3];
            let tz = mat[2][0] * p.x + mat[2][1] * p.y + mat[2][2] * p.z + mat[2][3];
            c + Vec3::new(tx, ty, tz) + t
        } else {
            *v + t
        };
        *v = *v + (goal - *v) * w;
    }
    Ok(out)
}

pub(crate) fn apply_displace(
    mesh: &PolyMesh,
    strength: f64,
    mid_level: f64,
    direction: &str,
) -> Result<PolyMesh, String> {
    if !strength.is_finite() || !mid_level.is_finite() {
        return Err("[CHECK] displace strength/mid_level must be finite".into());
    }
    let dir_kind = direction.trim().to_ascii_lowercase();
    if !matches!(dir_kind.as_str(), "normal" | "x" | "y" | "z") {
        return Err(format!(
            "[CHECK] displace direction '{direction}' must be normal/x/y/z"
        ));
    }
    let normals = local_vertex_normals(mesh);
    let mut out = mesh.clone();
    for (i, v) in out.verts.iter_mut().enumerate() {
        let tex = (v.x * 2.1).sin() * (v.y * 1.7).sin() * (v.z * 1.3).sin() * 0.5 + 0.5;
        let amount = (tex - mid_level) * strength;
        let dir = match dir_kind.as_str() {
            "x" => Vec3::X,
            "y" => Vec3::Y,
            "z" => Vec3::Z,
            _ => normals[i],
        };
        *v = *v + dir * amount;
    }
    Ok(out)
}

pub(crate) fn apply_warp(
    mesh: &PolyMesh,
    center: [f64; 3],
    axis: [f64; 3],
    angle_deg: f64,
    falloff_radius: f64,
) -> PolyMesh {
    let mut out = mesh.clone();
    let c = Vec3::new(center[0], center[1], center[2]);
    let a = Vec3::new(axis[0], axis[1], axis[2]);
    let a_len = a.len();
    if a_len <= 1e-12 || !(falloff_radius > 0.0) {
        return out;
    }
    let axis_u = a * (1.0 / a_len);
    for v in out.verts.iter_mut() {
        let rel = *v - c;
        let d = rel.len();
        let w = if d >= falloff_radius {
            0.0
        } else {
            0.5 * (1.0 + (std::f64::consts::PI * d / falloff_radius).cos())
        };
        *v = c + rotate_about_axis(rel, axis_u, angle_deg.to_radians() * w);
    }
    out
}

pub(crate) fn apply_weight_proximity(
    mesh: &PolyMesh,
    center: [f64; 3],
    falloff_radius: f64,
) -> PolyMesh {
    let mut out = mesh.clone();
    if !(falloff_radius > 0.0) {
        return out;
    }
    let c = Vec3::new(center[0], center[1], center[2]);
    let weights: Vec<f32> = mesh
        .verts
        .iter()
        .map(|v| {
            let d = (*v - c).len();
            if d >= falloff_radius {
                0.0
            } else {
                (0.5 * (1.0 + (std::f64::consts::PI * d / falloff_radius).cos())) as f32
            }
        })
        .collect();
    for face in &mut out.faces {
        face.colors = face
            .verts
            .iter()
            .map(|&vi| {
                let w = weights[vi];
                [w, w, w, 1.0]
            })
            .collect();
    }
    out
}

pub(crate) fn apply_mask(
    mesh: &PolyMesh,
    center: [f64; 3],
    falloff_radius: f64,
    invert: bool,
) -> PolyMesh {
    let mut out = mesh.clone();
    if !(falloff_radius > 0.0) {
        return out;
    }
    let c = Vec3::new(center[0], center[1], center[2]);
    out.faces.retain(|face| {
        let centroid = face
            .verts
            .iter()
            .fold(Vec3::ZERO, |acc, &vi| acc + mesh.verts[vi])
            * (1.0 / face.verts.len().max(1) as f64);
        let inside = (centroid - c).len() < falloff_radius;
        inside == invert
    });
    out
}
