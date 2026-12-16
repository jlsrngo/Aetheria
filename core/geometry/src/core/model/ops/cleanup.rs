//! BMesh-style operators: cleanup (`geometry::core::model::ops::cleanup`, parity G39 split).

use super::*;
use crate::modifiers::helpers::{cotangent_weight, solve_dense_system};

/// Merges vertices closer than `dist` (Blender BMesh `remove_doubles`).
/// Vertices within `dist` form connected clusters; the survivor of a
/// two-vert cluster is its lowest index, of larger clusters the member
/// nearest the cluster centroid (Blender deduplicate_target_calc_fn).
/// Faces whose remapped loop repeats a vertex split at the repeat
/// (keeping valid sub-polygons) instead of being dropped whole
/// (audit A23). Corner and per-vertex layers follow the merge.
pub fn remove_doubles(mesh: &PolyMesh, dist: f64, op_id: u32) -> Result<PolyMesh, String> {
    if !(dist.is_finite() && dist >= 0.0) {
        return Err("[CHECK] remove_doubles dist must be finite and >= 0".into());
    }
    // Connected clusters of the within-dist graph (spatial hash search).
    fn find(parent: &mut [usize], mut x: usize) -> usize {
        while parent[x] != x {
            parent[x] = parent[parent[x]];
            x = parent[x];
        }
        x
    }
    let cell = if dist > 0.0 { dist } else { 1e-12 };
    let mut parent: Vec<usize> = (0..mesh.verts.len()).collect();
    let mut grid: BTreeMap<(i64, i64, i64), Vec<usize>> = BTreeMap::new();
    for (i, p) in mesh.verts.iter().enumerate() {
        let key = (
            (p.x / cell).floor() as i64,
            (p.y / cell).floor() as i64,
            (p.z / cell).floor() as i64,
        );
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    if let Some(cands) = grid.get(&(key.0 + dx, key.1 + dy, key.2 + dz)) {
                        for &c in cands {
                            if (mesh.verts[c] - *p).len() <= dist {
                                let (ra, rb) = (find(&mut parent, i), find(&mut parent, c));
                                if ra != rb {
                                    parent[ra] = rb;
                                }
                            }
                        }
                    }
                }
            }
        }
        grid.entry(key).or_default().push(i);
    }
    let mut clusters: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for i in 0..mesh.verts.len() {
        let root = find(&mut parent, i);
        clusters.entry(root).or_default().push(i);
    }
    let mut remap: Vec<usize> = vec![usize::MAX; mesh.verts.len()];
    let mut targets: Vec<usize> = Vec::new();
    for members in clusters.values() {
        let target = if members.len() == 2 {
            members[0]
        } else {
            let mut centroid = Vec3::ZERO;
            for &vi in members {
                centroid += mesh.verts[vi];
            }
            centroid = centroid * (1.0 / members.len() as f64);
            *members
                .iter()
                .min_by(|&&a, &&b| {
                    let da = (mesh.verts[a] - centroid).len_sq();
                    let db = (mesh.verts[b] - centroid).len_sq();
                    da.total_cmp(&db).then(a.cmp(&b))
                })
                .unwrap()
        };
        targets.push(target);
        for &vi in members {
            remap[vi] = target;
        }
    }
    targets.sort_unstable();
    let mut compact: BTreeMap<usize, usize> = BTreeMap::new();
    let mut verts: Vec<Vec3> = Vec::new();
    for &old in &targets {
        compact.insert(old, verts.len());
        verts.push(mesh.verts[old]);
    }
    // Split a remapped loop at repeated vertices into simple sub-loops
    // (entries are (compacted vert, original corner position)).
    fn split_loop_entries(entries: Vec<(usize, usize)>) -> Vec<Vec<(usize, usize)>> {
        let mut dup: Option<(usize, usize)> = None;
        'outer: for i in 0..entries.len() {
            for j in (i + 1)..entries.len() {
                if entries[i].0 == entries[j].0 {
                    dup = Some((i, j));
                    break 'outer;
                }
            }
        }
        let Some((i, j)) = dup else {
            return vec![entries];
        };
        let a: Vec<(usize, usize)> = entries[i..j].to_vec();
        let mut b: Vec<(usize, usize)> = entries[j..].to_vec();
        b.extend_from_slice(&entries[..i]);
        let mut out = Vec::new();
        out.extend(split_loop_entries(a));
        out.extend(split_loop_entries(b));
        out
    }
    let mut out = mesh.clone();
    out.verts = verts;
    out.faces.clear();
    let mut new_uv_layers: BTreeMap<String, Vec<Vec<[f32; 2]>>> = mesh
        .uv_layers
        .keys()
        .map(|k| (k.clone(), Vec::new()))
        .collect();
    for (fi, face) in mesh.faces.iter().enumerate() {
        let arity = face.verts.len();
        let mut entries: Vec<(usize, usize)> = Vec::with_capacity(arity);
        for (pos, &vi) in face.verts.iter().enumerate() {
            let nv = compact[&remap[vi]];
            if entries.last().map(|e| e.0) != Some(nv) {
                entries.push((nv, pos));
            }
        }
        if entries.len() >= 2 && entries.first().map(|e| e.0) == entries.last().map(|e| e.0) {
            entries.pop();
        }
        if entries.len() < 3 {
            continue;
        }
        for sub in split_loop_entries(entries) {
            if sub.len() < 3 {
                continue;
            }
            let mut nf = face.clone();
            nf.verts = sub.iter().map(|e| e.0).collect();
            nf.op_id = op_id;
            if face.uvs.len() == arity {
                nf.uvs = sub.iter().map(|e| face.uvs[e.1]).collect();
            } else {
                nf.uvs.clear();
            }
            if face.colors.len() == arity {
                nf.colors = sub.iter().map(|e| face.colors[e.1]).collect();
            } else {
                nf.colors.clear();
            }
            if face.corner_normals.len() == arity {
                nf.corner_normals = sub.iter().map(|e| face.corner_normals[e.1]).collect();
            } else {
                nf.corner_normals.clear();
            }
            out.faces.push(nf);
            for (name, orig_layers) in &mesh.uv_layers {
                let entry = match orig_layers.get(fi) {
                    Some(uvs) if uvs.len() == arity => {
                        sub.iter().map(|e| uvs[e.1]).collect()
                    }
                    _ => Vec::new(),
                };
                new_uv_layers
                    .get_mut(name)
                    .expect("uv layer seeded above")
                    .push(entry);
            }
        }
    }
    out.uv_layers = new_uv_layers;
    // Per-vertex layers follow the survivor map; creases remap/drop.
    if mesh.vertex_normals.len() == mesh.verts.len() {
        out.vertex_normals = targets.iter().map(|&old| mesh.vertex_normals[old]).collect();
    } else {
        out.vertex_normals.clear();
    }
    if mesh.skin_vertices.len() == mesh.verts.len() {
        out.skin_vertices = targets
            .iter()
            .map(|&old| mesh.skin_vertices[old].clone())
            .collect();
    } else {
        out.skin_vertices.clear();
    }
    if !mesh.edge_creases.is_empty() {
        let mut new_creases: BTreeMap<(usize, usize), f32> = BTreeMap::new();
        for (&(a, b), &w) in &mesh.edge_creases {
            if a >= remap.len() || b >= remap.len() {
                continue;
            }
            let (na, nb) = (compact[&remap[a]], compact[&remap[b]]);
            if na == nb {
                continue;
            }
            let key = if na <= nb { (na, nb) } else { (nb, na) };
            let e = new_creases.entry(key).or_insert(w);
            if w > *e {
                *e = w;
            }
        }
        out.edge_creases = new_creases;
    }
    Ok(out)
}

struct LaplacianLoop {
    prev: usize,
    curr: usize,
    next: usize,
    f: [f64; 3],
}

/// Matrix-free PCG solve of the normal equations `(AᵀA) x = Aᵀ rhs` for
/// the sparse implicit-Laplacian system (audit K8), where `rows` are the
/// assembled sparse rows of `A`. Jacobi preconditioner from `diag(AᵀA)`;
/// warm-started at the current unknown positions. Returns `None` on
/// breakdown/non-convergence (caller keeps the input positions, matching
/// the dense path's contract).
fn pcg_normal_solve(
    rows: &[BTreeMap<usize, f64>],
    rhs: &[[f64; 3]],
    x0: &[Vec3],
) -> Option<Vec<Vec3>> {
    let nv = rhs.len();
    if nv == 0 || rows.len() != nv || x0.len() != nv {
        return None;
    }
    let mut diag = vec![0.0f64; nv];
    for row in rows {
        for (&i, &v) in row {
            diag[i] += v * v;
        }
    }
    for d in diag.iter_mut() {
        if *d <= 0.0 || !d.is_finite() {
            *d = 1.0;
        }
    }
    let matvec = |x: &[f64], out: &mut [f64]| {
        // t = A x
        let mut t = vec![0.0f64; nv];
        for (r, row) in rows.iter().enumerate() {
            let mut s = 0.0;
            for (&i, &v) in row {
                s += v * x[i];
            }
            t[r] = s;
        }
        // out = Aᵀ t
        out.iter_mut().for_each(|v| *v = 0.0);
        for (r, row) in rows.iter().enumerate() {
            for (&i, &v) in row {
                out[i] += v * t[r];
            }
        }
    };
    let max_iter = (4 * nv).clamp(2000, 30_000);
    let mut solution = vec![Vec3::ZERO; nv];
    for c in 0..3 {
        // b = Aᵀ rhs_c
        let mut b = vec![0.0f64; nv];
        for (r, row) in rows.iter().enumerate() {
            for (&i, &v) in row {
                b[i] += v * rhs[r][c];
            }
        }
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

/// One implicit cotangent-Laplacian sweep (Blender `bmo_smooth_laplacian_vert_exec`
/// system): selected faces are faces whose vertices are all selected; unknown
/// variables are the selected, non-degenerate vertices; all other vertices
/// stay fixed and contribute to the right-hand side. `lambda` drives both the
/// interior cotangent term (`lambda_factor`) and the boundary term
/// (`lambda_border`). Systems above 1500 unknowns solve the same sparse
/// system with a matrix-free PCG normal-equations iteration (audit K8:
/// no dense matrix and no fidelity cliff at the threshold).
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
    let mut border_edges: Vec<(usize, usize, f64)> = Vec::new();
    for (&(a, b), &c) in &edge_count {
        if c == 1 && !(selected.contains(&a) && selected.contains(&b)) {
            let len = (positions[a] - positions[b]).len();
            if len > min_area {
                let w = 1.0 / len;
                vlengths[a] += w;
                vlengths[b] += w;
                border_edges.push((a, b, w));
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
            let w1 = cotangent_weight(pc, pn, pp) / 2.0;
            let w2 = cotangent_weight(pn, pp, pc) / 2.0;
            let w3 = cotangent_weight(pp, pc, pn) / 2.0;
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
    let mut rows: Vec<BTreeMap<usize, f64>> = vec![BTreeMap::new(); unk];
    let mut rhs: Vec<[f64; 3]> = unknowns
        .iter()
        .map(|&v| {
            let p = positions[v];
            [p.x, p.y, p.z]
        })
        .collect();
    for (i, &v) in unknowns.iter().enumerate() {
        *rows[i].entry(i).or_default() += if vert_boundary[v] {
            1.0 + lambda * 2.0
        } else {
            1.0 + lambda / (4.0 * ring_areas[v])
        };
    }
    // Entries for one row (unknown) into a column vertex; fixed columns move
    // to the right-hand side.
    fn add_sparse(
        rows: &mut Vec<BTreeMap<usize, f64>>,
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
            *rows[row].entry(col).or_default() += val;
        } else {
            let p = positions[col_vert];
            rhs[row][0] -= val * p.x;
            rhs[row][1] -= val * p.y;
            rhs[row][2] -= val * p.z;
        }
    }
    for t in &triples {
        if ok(t.prev) {
            add_sparse(&mut rows, &mut rhs, &unk_index, positions, t.prev, t.curr, t.f[1] * vw[t.prev]);
            add_sparse(&mut rows, &mut rhs, &unk_index, positions, t.prev, t.next, t.f[0] * vw[t.prev]);
        }
        if ok(t.curr) {
            add_sparse(&mut rows, &mut rhs, &unk_index, positions, t.curr, t.next, t.f[2] * vw[t.curr]);
            add_sparse(&mut rows, &mut rhs, &unk_index, positions, t.curr, t.prev, t.f[1] * vw[t.curr]);
        }
        if ok(t.next) {
            add_sparse(&mut rows, &mut rhs, &unk_index, positions, t.next, t.curr, t.f[2] * vw[t.next]);
            add_sparse(&mut rows, &mut rhs, &unk_index, positions, t.next, t.prev, t.f[0] * vw[t.next]);
        }
    }
    for &(a, b, w) in &border_edges {
        if !zerola[a] && !zerola[b] {
            add_sparse(&mut rows, &mut rhs, &unk_index, positions, a, b, w * vl[a]);
            add_sparse(&mut rows, &mut rhs, &unk_index, positions, b, a, w * vl[b]);
        }
    }

    // Small systems keep the exact dense solve; large systems solve the
    // same sparse system by PCG on the normal equations (audit K8).
    let solution: Vec<[f64; 3]> = if unk <= 1500 {
        let mut mat = vec![vec![0.0f64; unk]; unk];
        for (i, row) in rows.iter().enumerate() {
            for (&c, &v) in row {
                mat[i][c] = v;
            }
        }
        let Some(sol) = solve_dense_system(mat, rhs) else {
            return positions.clone();
        };
        sol
    } else {
        let x0: Vec<Vec3> = unknowns.iter().map(|&v| positions[v]).collect();
        let Some(sol) = pcg_normal_solve(&rows, &rhs, &x0) else {
            return positions.clone();
        };
        sol.iter().map(|p| [p.x, p.y, p.z]).collect()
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
    fn smooth_laplacian_over_1500_unknowns_uses_pcg_path() {
        // 41x41 grid: 1681 unknowns > 1500 threshold, so the implicit
        // system takes the sparse PCG path (audit K8) instead of the
        // former explicit-Jacobi fidelity cliff.
        let n_dim = 41usize;
        let mut mesh = PolyMesh::new();
        for row in 0..n_dim {
            for col in 0..n_dim {
                mesh.add_vert(Vec3::new(col as f64, row as f64, 0.0));
            }
        }
        for row in 0..n_dim - 1 {
            for col in 0..n_dim - 1 {
                let a = row * n_dim + col;
                mesh.faces.push(Face::new(
                    smallvec::smallvec![a, a + 1, a + 1 + n_dim, a + n_dim],
                    1,
                    1,
                ));
            }
        }
        let center = 20 * n_dim + 20;
        mesh.verts[center].z = 1.0;
        let all: Vec<usize> = (0..n_dim * n_dim).collect();
        let out = smooth_laplacian_verts(&mesh, &all, 1.0, 1, 1).unwrap();
        assert!(out.verts.iter().all(|v| v.is_finite()));
        // Spike pulled down toward the plane, implicit height mostly kept.
        assert!(
            out.verts[center].z > 0.5 && out.verts[center].z < 1.0,
            "center z={}",
            out.verts[center].z
        );
        // x/y symmetry of the PCG solution around the spike.
        let px = out.verts[center + 1].z;
        let py = out.verts[center + n_dim].z;
        assert!((px - py).abs() < 1e-9, "symmetry {px} vs {py}");
        let before: f64 = mesh.verts.iter().map(|v| v.z * v.z).sum();
        let after: f64 = out.verts.iter().map(|v| v.z * v.z).sum();
        assert!(after < before, "roughness {before} -> {after}");
        // lambda = 0 is the identity even on the PCG path.
        let id = smooth_laplacian_verts(&mesh, &all, 0.0, 1, 1).unwrap();
        assert_eq!(id.verts, mesh.verts);
    }

    #[test]
    fn smooth_laplacian_rejects_nonfinite_factor_and_bad_index() {
        let mesh = grid_3x3();
        assert!(smooth_laplacian_verts(&mesh, &[0], f64::NAN, 1, 1).is_err());
        assert!(smooth_laplacian_verts(&mesh, &[99], 0.5, 1, 1).is_err());
    }

    #[test]
    fn remove_doubles_cluster_survivor_is_nearest_centroid() {
        // Audit A23: clusters of 3+ keep the member nearest the cluster
        // centroid (Blender deduplicate_target_calc_fn), not the first
        // occurrence. Chain A(0)-B(0.9)-C(1.8) at dist=1.0 clusters all
        // three; centroid x=0.9 is B itself.
        let mut m = PolyMesh::new();
        for v in [
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(0.9, 0.0, 0.0),
            Vec3::new(1.8, 0.0, 0.0),
        ] {
            m.add_vert(v);
        }
        let out = remove_doubles(&m, 1.0, 1).unwrap();
        assert_eq!(out.verts.len(), 1, "chain clusters into one vert");
        assert!(
            (out.verts[0].x - 0.9).abs() < 1e-9,
            "survivor must be the centroid-nearest member B, got {:?}",
            out.verts[0]
        );
    }

    #[test]
    fn remove_doubles_splits_face_at_repeated_vert() {
        // Audit A23: merging two verts of one pentagon makes the loop
        // repeat the survivor; Blender splits the loop at the repeat
        // (keeping the valid sub-polygon) instead of dropping the face.
        let mut m = PolyMesh::new();
        for v in [
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(2.0, 0.5, 0.0),
            Vec3::new(1.05, 0.05, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
        ] {
            m.add_vert(v);
        }
        let f = m.add_face(smallvec::smallvec![0, 1, 2, 3, 4], 1, None);
        m.faces[f].uvs = vec![[0.0, 0.0], [1.0, 0.0], [2.0, 0.0], [3.0, 0.0], [4.0, 0.0]];
        let out = remove_doubles(&m, 0.1, 1).unwrap();
        assert_eq!(out.faces.len(), 1, "valid sub-polygon survives as one face");
        assert_eq!(out.faces[0].verts.len(), 3);
        assert_eq!(out.faces[0].uvs.len(), 3);
        // Surviving corners are original positions 3 (survivor), 4, 0.
        assert_eq!(out.faces[0].uvs[0], [3.0, 0.0]);
        assert_eq!(out.faces[0].uvs[1], [4.0, 0.0]);
        assert_eq!(out.faces[0].uvs[2], [0.0, 0.0]);
    }
}
