//! BMesh-style operators: cleanup (`geometry::core::model::ops::cleanup`, parity G39 split).

use super::*;

/// Merges vertices closer than `dist` (first occurrence wins), dropping
/// degenerate faces (Blender BMesh `remove_doubles`).
pub fn remove_doubles(mesh: &PolyMesh, dist: f64, op_id: u32) -> Result<PolyMesh, String> {
    if !(dist.is_finite() && dist >= 0.0) {
        return Err("[CHECK] remove_doubles dist must be finite and >= 0".into());
    }
    // Spatial hash by cell size = dist (fallback: exact duplicates at dist 0).
    let cell = if dist > 0.0 { dist } else { 1e-12 };
    let mut grid: BTreeMap<(i64, i64, i64), Vec<usize>> = BTreeMap::new();
    let mut remap: Vec<usize> = vec![usize::MAX; mesh.verts.len()];
    let mut kept: Vec<usize> = Vec::new();
    for (i, p) in mesh.verts.iter().enumerate() {
        let key = (
            (p.x / cell).floor() as i64,
            (p.y / cell).floor() as i64,
            (p.z / cell).floor() as i64,
        );
        let mut found: Option<usize> = None;
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    if let Some(cands) = grid.get(&(key.0 + dx, key.1 + dy, key.2 + dz)) {
                        for &c in cands {
                            if (mesh.verts[c] - *p).len() <= dist {
                                found = Some(c);
                                break;
                            }
                        }
                    }
                    if found.is_some() {
                        break;
                    }
                }
                if found.is_some() {
                    break;
                }
            }
            if found.is_some() {
                break;
            }
        }
        match found {
            Some(c) => remap[i] = c,
            None => {
                remap[i] = i;
                kept.push(i);
                grid.entry(key).or_default().push(i);
            }
        }
    }
    let mut compact: BTreeMap<usize, usize> = BTreeMap::new();
    let mut verts: Vec<Vec3> = Vec::new();
    for &old in &kept {
        compact.insert(old, verts.len());
        verts.push(mesh.verts[old]);
    }
    let mut out = mesh.clone();
    out.verts = verts;
    let mut new_faces: Vec<Face> = Vec::new();
    for face in &mesh.faces {
        let mapped: Vec<usize> = face
            .verts
            .iter()
            .map(|&vi| compact[&remap[vi]])
            .collect();
        if let Some(clean) = op_clean_loop(mapped) {
            let uv_map = op_uv_map(face);
            new_faces.push(op_make_face(face, clean, op_id, &uv_map));
        }
    }
    out.faces = new_faces;
    Ok(out)
}
/// Blender `cotangent_tri_weight_v3`: cotangent of the angle at `p`.
fn laplacian_cot(p: Vec3, q: Vec3, r: Vec3) -> f64 {
    let u = q - p;
    let v = r - p;
    let c_len = u.cross(v).len();
    if c_len > f32::EPSILON as f64 {
        u.dot(v) / c_len
    } else {
        0.0
    }
}

struct LaplacianLoop {
    prev: usize,
    curr: usize,
    next: usize,
    f: [f64; 3],
}

/// Dense Gaussian elimination (partial pivoting) for 3 right-hand sides.
fn laplacian_solve_dense(mut a: Vec<Vec<f64>>, mut rhs: Vec<[f64; 3]>) -> Option<Vec<[f64; 3]>> {
    let n = rhs.len();
    for col in 0..n {
        let pivot = (col..n).max_by(|&x, &y| {
            a[x][col]
                .abs()
                .partial_cmp(&a[y][col].abs())
                .unwrap_or(std::cmp::Ordering::Equal)
        })?;
        if a[pivot][col].abs() < 1e-14 {
            return None;
        }
        if pivot != col {
            a.swap(pivot, col);
            rhs.swap(pivot, col);
        }
        let inv = 1.0 / a[col][col];
        for row in (col + 1)..n {
            let fac = a[row][col] * inv;
            if fac == 0.0 {
                continue;
            }
            for k in col..n {
                a[row][k] -= fac * a[col][k];
            }
            for c in 0..3 {
                rhs[row][c] -= fac * rhs[col][c];
            }
        }
    }
    let mut x = vec![[0.0f64; 3]; n];
    for i in (0..n).rev() {
        for c in 0..3 {
            let mut s = rhs[i][c];
            for k in (i + 1)..n {
                s -= a[i][k] * x[k][c];
            }
            x[i][c] = s / a[i][i];
        }
    }
    Some(x)
}

/// One implicit cotangent-Laplacian sweep (Blender `bmo_smooth_laplacian_vert_exec`
/// system): selected faces are faces whose vertices are all selected; unknown
/// variables are the selected, non-degenerate vertices; all other vertices
/// stay fixed and contribute to the right-hand side. `lambda` drives both the
/// interior cotangent term (`lambda_factor`) and the boundary term
/// (`lambda_border`). Systems above 1500 unknowns use an explicit
/// cotangent-weighted Jacobi fallback with the same weights.
fn laplacian_implicit_sweep(
    mesh: &PolyMesh,
    selected: &BTreeSet<usize>,
    lambda: f64,
) -> Vec<Vec3> {
    let positions = &mesh.verts;
    let n = positions.len();
    let min_area = 1e-5f64;

    let mut edge_count: BTreeMap<(usize, usize), usize> = BTreeMap::new();
    for face in &mesh.faces {
        let m = face.verts.len();
        for i in 0..m {
            let a = face.verts[i];
            let b = face.verts[(i + 1) % m];
            if a != b && a < n && b < n {
                *edge_count.entry(if a < b { (a, b) } else { (b, a) }).or_default() += 1;
            }
        }
    }
    let face_selected: Vec<bool> = mesh
        .faces
        .iter()
        .map(|f| f.verts.iter().all(|v| selected.contains(v)))
        .collect();
    let mut vert_boundary = vec![false; n];
    for (&(a, b), &c) in &edge_count {
        if c == 1 {
            vert_boundary[a] = true;
            vert_boundary[b] = true;
        }
    }
    for (fi, face) in mesh.faces.iter().enumerate() {
        if !face_selected[fi] {
            for &v in &face.verts {
                if v < n {
                    vert_boundary[v] = true;
                }
            }
        }
    }

    let mut zerola = vec![false; n];
    let mut vlengths = vec![0.0f64; n];
    let mut border_weights: Vec<BTreeMap<usize, f64>> = vec![BTreeMap::new(); n];
    let mut border_edges: Vec<(usize, usize, f64)> = Vec::new();
    for (&(a, b), &c) in &edge_count {
        if c == 1 && !(selected.contains(&a) && selected.contains(&b)) {
            let len = (positions[a] - positions[b]).len();
            if len > min_area {
                let w = 1.0 / len;
                vlengths[a] += w;
                vlengths[b] += w;
                border_edges.push((a, b, w));
                border_weights[a].insert(b, w);
                border_weights[b].insert(a, w);
            } else {
                zerola[a] = true;
                zerola[b] = true;
            }
        }
    }

    let mut ring_areas = vec![0.0f64; n];
    let mut vweights = vec![0.0f64; n];
    let mut triples: Vec<LaplacianLoop> = Vec::new();
    for (fi, face) in mesh.faces.iter().enumerate() {
        if !face_selected[fi] {
            continue;
        }
        let m = face.verts.len();
        if m < 3 {
            continue;
        }
        for i in 0..m {
            let prev = face.verts[(i + m - 1) % m];
            let curr = face.verts[i];
            let next = face.verts[(i + 1) % m];
            if prev >= n || curr >= n || next >= n {
                continue;
            }
            let (pp, pc, pn) = (positions[prev], positions[curr], positions[next]);
            let areaf = (pc - pp).cross(pn - pp).len() * 0.5;
            if areaf < min_area {
                zerola[curr] = true;
            }
            ring_areas[prev] += areaf;
            ring_areas[curr] += areaf;
            ring_areas[next] += areaf;
            let w1 = laplacian_cot(pc, pn, pp) / 2.0;
            let w2 = laplacian_cot(pn, pp, pc) / 2.0;
            let w3 = laplacian_cot(pp, pc, pn) / 2.0;
            vweights[prev] += w1 + w2;
            vweights[curr] += w2 + w3;
            vweights[next] += w1 + w3;
            triples.push(LaplacianLoop {
                prev,
                curr,
                next,
                f: [w1, w2, w3],
            });
        }
    }

    let ok = |v: usize| !zerola[v] && !vert_boundary[v];
    let mut unk_index = vec![usize::MAX; n];
    let mut unknowns: Vec<usize> = Vec::new();
    for &v in selected {
        if !zerola[v] && ring_areas[v] != 0.0 {
            unk_index[v] = unknowns.len();
            unknowns.push(v);
        }
    }
    if unknowns.is_empty() {
        return positions.clone();
    }

    // Unscaled cotangent neighbor weights (explicit fallback).
    let mut f_neigh: Vec<BTreeMap<usize, f64>> = vec![BTreeMap::new(); n];
    for t in &triples {
        if ok(t.prev) {
            *f_neigh[t.prev].entry(t.curr).or_default() += t.f[1];
            *f_neigh[t.prev].entry(t.next).or_default() += t.f[0];
        }
        if ok(t.curr) {
            *f_neigh[t.curr].entry(t.next).or_default() += t.f[2];
            *f_neigh[t.curr].entry(t.prev).or_default() += t.f[1];
        }
        if ok(t.next) {
            *f_neigh[t.next].entry(t.curr).or_default() += t.f[2];
            *f_neigh[t.next].entry(t.prev).or_default() += t.f[0];
        }
    }

    if unknowns.len() > 1500 {
        let mut out = positions.clone();
        for &v in &unknowns {
            if vert_boundary[v] {
                let bw = &border_weights[v];
                if bw.is_empty() {
                    continue;
                }
                let s: f64 = bw.values().sum();
                let mut avg = Vec3::ZERO;
                for (&ni, &w) in bw {
                    avg += positions[ni] * w;
                }
                avg = avg * (1.0 / s);
                let k = (2.0 * lambda).clamp(0.0, 1.0);
                out[v] = positions[v] + (avg - positions[v]) * k;
            } else {
                let fw = &f_neigh[v];
                let s: f64 = fw.values().sum();
                if s == 0.0 {
                    continue;
                }
                let mut avg = Vec3::ZERO;
                for (&ni, &w) in fw {
                    avg += positions[ni] * w;
                }
                avg = avg * (1.0 / s);
                let k = (lambda / (4.0 * ring_areas[v])).clamp(0.0, 1.0);
                out[v] = positions[v] + (avg - positions[v]) * k;
            }
        }
        return out;
    }

    let vw: Vec<f64> = (0..n)
        .map(|i| {
            let w = vweights[i] * ring_areas[i];
            if w == 0.0 {
                0.0
            } else {
                -lambda / (4.0 * w)
            }
        })
        .collect();
    let vl: Vec<f64> = (0..n)
        .map(|i| {
            if vlengths[i] == 0.0 {
                0.0
            } else {
                -lambda * 2.0 / vlengths[i]
            }
        })
        .collect();

    let unk = unknowns.len();
    let mut mat = vec![vec![0.0f64; unk]; unk];
    let mut rhs: Vec<[f64; 3]> = unknowns
        .iter()
        .map(|&v| {
            let p = positions[v];
            [p.x, p.y, p.z]
        })
        .collect();
    for (i, &v) in unknowns.iter().enumerate() {
        mat[i][i] = if vert_boundary[v] {
            1.0 + lambda * 2.0
        } else {
            1.0 + lambda / (4.0 * ring_areas[v])
        };
    }
    // Entries for one row (unknown) into a column vertex; fixed columns move
    // to the right-hand side.
    fn add_entry(
        mat: &mut Vec<Vec<f64>>,
        rhs: &mut Vec<[f64; 3]>,
        unk_index: &[usize],
        positions: &[Vec3],
        row_vert: usize,
        col_vert: usize,
        val: f64,
    ) {
        let row = unk_index[row_vert];
        if row == usize::MAX {
            return;
        }
        let col = unk_index[col_vert];
        if col != usize::MAX {
            mat[row][col] += val;
        } else {
            let p = positions[col_vert];
            rhs[row][0] -= val * p.x;
            rhs[row][1] -= val * p.y;
            rhs[row][2] -= val * p.z;
        }
    }
    for t in &triples {
        if ok(t.prev) {
            add_entry(&mut mat, &mut rhs, &unk_index, positions, t.prev, t.curr, t.f[1] * vw[t.prev]);
            add_entry(&mut mat, &mut rhs, &unk_index, positions, t.prev, t.next, t.f[0] * vw[t.prev]);
        }
        if ok(t.curr) {
            add_entry(&mut mat, &mut rhs, &unk_index, positions, t.curr, t.next, t.f[2] * vw[t.curr]);
            add_entry(&mut mat, &mut rhs, &unk_index, positions, t.curr, t.prev, t.f[1] * vw[t.curr]);
        }
        if ok(t.next) {
            add_entry(&mut mat, &mut rhs, &unk_index, positions, t.next, t.curr, t.f[2] * vw[t.next]);
            add_entry(&mut mat, &mut rhs, &unk_index, positions, t.next, t.prev, t.f[0] * vw[t.next]);
        }
    }
    for &(a, b, w) in &border_edges {
        if !zerola[a] && !zerola[b] {
            add_entry(&mut mat, &mut rhs, &unk_index, positions, a, b, w * vl[a]);
            add_entry(&mut mat, &mut rhs, &unk_index, positions, b, a, w * vl[b]);
        }
    }

    let Some(solution) = laplacian_solve_dense(mat, rhs) else {
        return positions.clone();
    };
    let mut out = positions.clone();
    for (i, &v) in unknowns.iter().enumerate() {
        out[v] = Vec3::new(solution[i][0], solution[i][1], solution[i][2]);
    }
    // Blender validate_solution guard: revert endpoints of edges whose length
    // changed outside [0.15, 1.8]x (SMOOTH_LAPLACIAN_*_EDGE_PERCENTAGE).
    let mut revert = vec![false; n];
    for &(a, b) in edge_count.keys() {
        let len_old = (positions[a] - positions[b]).len();
        let len_new = (out[a] - out[b]).len();
        if len_new > len_old * 1.8 || len_new < len_old * 0.15 {
            revert[a] = true;
            revert[b] = true;
        }
    }
    for v in 0..n {
        if revert[v] {
            out[v] = positions[v];
        }
    }
    out
}

/// Implicit cotangent-Laplacian smoothing of the selected vertices (Blender
/// BMesh `smooth_laplacian`, kernel parity K8): solves Blender's implicit
/// system once per iteration with `factor` as both `lambda_factor` and
/// `lambda_border`; weights are rebuilt from current positions each iteration.
/// Selected faces are faces whose vertices are all in `vert_indices`; vertices
/// without selected faces (and degenerate `zerola` vertices) stay fixed.
pub fn smooth_laplacian_verts(
    mesh: &PolyMesh,
    vert_indices: &[usize],
    factor: f64,
    iterations: usize,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if !factor.is_finite() {
        return Err("[CHECK] smooth_laplacian_verts factor must be finite".into());
    }
    let selected: BTreeSet<usize> = vert_indices.iter().copied().collect();
    for &vi in &selected {
        if vi >= mesh.verts.len() {
            return Err(format!("[CHECK] smooth_laplacian_verts index {vi} out of range"));
        }
    }
    let _ = op_id;
    if selected.is_empty() || mesh.verts.is_empty() || mesh.faces.is_empty() {
        return Ok(mesh.clone());
    }
    let lambda = factor.clamp(0.0, 1.0);
    let mut out = mesh.clone();
    for _ in 0..iterations.clamp(1, 64) {
        out.verts = laplacian_implicit_sweep(&out, &selected, lambda);
    }
    Ok(out)
}
/// Reverses winding of selected faces (Blender BMesh `reverse_faces` subset
/// of `normals` operator).
pub fn flip_faces(
    mesh: &PolyMesh,
    sel: &FaceSelector,
    op_id: u32,
) -> Result<PolyMesh, String> {
    let selected: BTreeSet<usize> = sel.select(mesh).into_iter().collect();
    let mut out = mesh.clone();
    for (fi, face) in out.faces.iter_mut().enumerate() {
        if selected.contains(&fi) {
            face.verts.reverse();
            if face.uvs.len() == face.verts.len() {
                face.uvs.reverse();
            }
            if face.colors.len() == face.verts.len() {
                face.colors.reverse();
            }
            face.op_id = op_id;
        }
    }
    Ok(out)
}
/// Recalculates outward winding from signed volume (Blender BMesh
/// `recalc_face_normals` outside mode).
pub fn recalc_outside_normals(mesh: &PolyMesh, op_id: u32) -> Result<PolyMesh, String> {
    let mut out = mesh.clone();
    out.ensure_outward_winding();
    for face in &mut out.faces {
        face.op_id = op_id;
    }
    Ok(out)
}
/// Fills the face color alpha of selected faces with `alpha` (Blender BMesh
/// `fill_attribute` color-channel equivalent for this mesh model: per-face
/// color alpha is the fillable scalar channel; RGB is preserved/white-init).
pub fn fill_attribute_alpha(
    mesh: &PolyMesh,
    sel: &FaceSelector,
    alpha: f64,
    op_id: u32,
) -> Result<PolyMesh, String> {
    let selected: BTreeSet<usize> = sel.select(mesh).into_iter().collect();
    let a = alpha.clamp(0.0, 1.0) as f32;
    let mut out = mesh.clone();
    for (fi, face) in out.faces.iter_mut().enumerate() {
        if selected.contains(&fi) {
            if face.colors.len() != face.verts.len() {
                face.colors = vec![[1.0, 1.0, 1.0, a]; face.verts.len()];
            } else {
                for c in &mut face.colors {
                    c[3] = a;
                }
            }
            face.op_id = op_id;
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid_3x3() -> PolyMesh {
        let mut mesh = PolyMesh::new();
        for row in 0..3 {
            for col in 0..3 {
                mesh.add_vert(Vec3::new(col as f64 - 1.0, row as f64 - 1.0, 0.0));
            }
        }
        for row in 0..2 {
            for col in 0..2 {
                let a = row * 3 + col;
                mesh.faces.push(Face::new(
                    smallvec::smallvec![a, a + 1, a + 4, a + 3],
                    1,
                    1,
                ));
            }
        }
        mesh
    }

    #[test]
    fn smooth_laplacian_implicit_reduces_spike_symmetrically() {
        let mut mesh = grid_3x3();
        mesh.verts[4].z = 1.0;
        let all: Vec<usize> = (0..9).collect();
        let out = smooth_laplacian_verts(&mesh, &all, 1.0, 1, 1).unwrap();
        // Center stays on axis. With lambda=1 the implicit center coefficient
        // is 1 + 1/(4*ring_area) where ring_area ~= 9.12 for the spiked grid,
        // giving z ~= 0.973 (explicit Jacobi factor 1 would zero it at once).
        assert!(out.verts[4].x.abs() < 1e-12 && out.verts[4].y.abs() < 1e-12);
        assert!(
            out.verts[4].z > 0.9 && out.verts[4].z < 0.99,
            "implicit spike height {}",
            out.verts[4].z
        );
        // D4 symmetry: corners share z and |x|,|y|; edge-mids share z.
        for &ci in &[2usize, 6, 8] {
            assert!((out.verts[ci].z - out.verts[0].z).abs() < 1e-12);
            assert!((out.verts[ci].x.abs() - out.verts[0].x.abs()).abs() < 1e-12);
            assert!((out.verts[ci].y.abs() - out.verts[0].y.abs()).abs() < 1e-12);
        }
        for &ei in &[3usize, 5, 7] {
            assert!((out.verts[ei].z - out.verts[1].z).abs() < 1e-12);
        }
        // Second implicit iteration smooths further.
        let out2 = smooth_laplacian_verts(&mesh, &all, 1.0, 2, 1).unwrap();
        assert!(out2.verts[4].z < out.verts[4].z);
    }

    #[test]
    fn smooth_laplacian_flat_interior_is_fixed_point() {
        // Interior vertex of a flat regular grid is discrete-harmonic for the
        // cotangent weights, so the implicit solve leaves it unchanged.
        let mesh = grid_3x3();
        let all: Vec<usize> = (0..9).collect();
        let out = smooth_laplacian_verts(&mesh, &all, 1.0, 1, 1).unwrap();
        assert!(
            (out.verts[4] - mesh.verts[4]).len() < 1e-12,
            "flat interior fixed point: {:?}",
            out.verts[4]
        );
    }

    #[test]
    fn smooth_laplacian_requires_selected_faces() {
        let mut mesh = grid_3x3();
        mesh.verts[4].z = 1.0;
        // Single vertex: no face is fully selected -> Blender no-op.
        let single = smooth_laplacian_verts(&mesh, &[4], 1.0, 1, 1).unwrap();
        assert_eq!(single.verts, mesh.verts);
        // One full quad selected: its vertices move, all others stay exact.
        let quad_sel = smooth_laplacian_verts(&mesh, &[0, 1, 3, 4], 1.0, 1, 1).unwrap();
        for v in [2usize, 5, 6, 7, 8] {
            assert_eq!(quad_sel.verts[v], mesh.verts[v], "vertex {v} must stay fixed");
        }
        assert!(
            [0usize, 1, 3, 4].iter().any(|&v| quad_sel.verts[v] != mesh.verts[v]),
            "selected quad vertices move"
        );
    }

    #[test]
    fn smooth_laplacian_rejects_nonfinite_factor_and_bad_index() {
        let mesh = grid_3x3();
        assert!(smooth_laplacian_verts(&mesh, &[0], f64::NAN, 1, 1).is_err());
        assert!(smooth_laplacian_verts(&mesh, &[99], 0.5, 1, 1).is_err());
    }
}
