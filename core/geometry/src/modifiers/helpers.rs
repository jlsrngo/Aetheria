//! Shared modifier helpers (axes, laplacian smoothing, vertex normals, closest point).
use crate::core::math::Vec3;
use crate::core::PolyMesh;

/// Blender `cotangent_tri_weight_v3`: cotangent of the angle at `p`
/// (0 when the triangle is degenerate). Shared by the implicit Laplacian
/// smoothing (K8) and anchored Laplacian deform (K12) kernels.
pub(crate) fn cotangent_weight(p: Vec3, q: Vec3, r: Vec3) -> f64 {
    let u = q - p;
    let v = r - p;
    let c_len = u.cross(v).len();
    if c_len > f32::EPSILON as f64 {
        u.dot(v) / c_len
    } else {
        0.0
    }
}

/// Dense Gaussian elimination with partial pivoting for three right-hand
/// sides; `None` when the system is (near-)singular. Shared linear solver
/// for the K8/K12 Laplacian kernels (substrate-size meshes only).
pub(crate) fn solve_dense_system(
    mut a: Vec<Vec<f64>>,
    mut rhs: Vec<[f64; 3]>,
) -> Option<Vec<[f64; 3]>> {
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

pub(crate) fn axis_unit(axis: char) -> Result<Vec3, String> {
    match axis.to_ascii_lowercase() {
        'x' => Ok(Vec3::X),
        'y' => Ok(Vec3::Y),
        'z' => Ok(Vec3::Z),
        other => Err(format!(
            "[CHECK] modifier axis must be x, y, or z (got '{other}')"
        )),
    }
}

pub(crate) fn rotate_about_axis(p: Vec3, axis: Vec3, angle_rad: f64) -> Vec3 {
    let (s, c) = angle_rad.sin_cos();
    p * c + axis.cross(p) * s + axis * (p.dot(axis) * (1.0 - c))
}

pub(crate) fn laplacian_positions(mesh: &PolyMesh, factor: f64, iterations: usize) -> Vec<Vec3> {
    let mut positions = mesh.verts.clone();
    if positions.is_empty() {
        return positions;
    }
    let mut neighbors: Vec<std::collections::BTreeSet<usize>> =
        vec![std::collections::BTreeSet::new(); positions.len()];
    for face in &mesh.faces {
        let m = face.verts.len();
        for i in 0..m {
            let a = face.verts[i];
            let b = face.verts[(i + 1) % m];
            if a != b && a < positions.len() && b < positions.len() {
                neighbors[a].insert(b);
                neighbors[b].insert(a);
            }
        }
    }
    let f = factor.clamp(0.0, 1.0);
    for _ in 0..iterations.max(1) {
        let prev = positions.clone();
        for (i, ns) in neighbors.iter().enumerate() {
            if ns.is_empty() {
                continue;
            }
            let mut avg = Vec3::ZERO;
            for &ni in ns {
                avg = avg + prev[ni];
            }
            avg = avg * (1.0 / ns.len() as f64);
            positions[i] = prev[i] + (avg - prev[i]) * f;
        }
    }
    positions
}

pub(crate) fn local_vertex_normals(mesh: &PolyMesh) -> Vec<Vec3> {
    let mut normals = vec![Vec3::ZERO; mesh.verts.len()];
    for face in &mesh.faces {
        if face.verts.len() < 3 {
            continue;
        }
        let a = mesh.verts[face.verts[0]];
        let b = mesh.verts[face.verts[1]];
        let c = mesh.verts[face.verts[2]];
        let n = (b - a).cross(c - a);
        for &vi in &face.verts {
            normals[vi] = normals[vi] + n;
        }
    }
    normals
        .iter()
        .map(|n| {
            let len = n.len();
            if len > 1e-12 {
                *n * (1.0 / len)
            } else {
                Vec3::Z
            }
        })
        .collect()
}

pub(crate) fn closest_point_on_triangle(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> Vec3 {
    // Ericson's ClosestPtPointTriangle.
    let ab = b - a;
    let ac = c - a;
    let ap = p - a;
    let d1 = ab.dot(ap);
    let d2 = ac.dot(ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return a;
    }
    let bp = p - b;
    let d3 = ab.dot(bp);
    let d4 = ac.dot(bp);
    if d3 >= 0.0 && d4 <= d3 {
        return b;
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return a + ab * v;
    }
    let cp = p - c;
    let d5 = ab.dot(cp);
    let d6 = ac.dot(cp);
    if d6 >= 0.0 && d5 <= d6 {
        return c;
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return a + ac * w;
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return b + (c - b) * w;
    }
    let denom = 1.0 / (va + vb + vc);
    let v = vb * denom;
    let w = vc * denom;
    a + ab * v + ac * w
}


