//! E3 — Dual-Contouring QEF Vertex Placement with Surface Nets Fallback (`enhanced/remesh.rs`).
//!
//! Takes the watertight Surface Nets mesh produced by `remesh_voxel`, gathers exact Hermite
//! triangle-plane samples `(p_i, n_i)` from the source mesh in each vertex's dual voxel cell,
//! solves a regularized 3×3 QEF `min_x sum (n_i·(x - p_i))^2 + λ||x - p_sn||^2`, clamps within
//! the cell, and falls back to the Surface Nets centroid whenever any incident face normal
//! would flip or collapse. Pure-CPU, deterministic, WASM-safe.

use crate::math::Vec3;
use crate::mesh::PolyMesh;

struct SrcTri {
    a: Vec3,
    b: Vec3,
    c: Vec3,
    n: Vec3,
    d: f64, // n · a
    min: Vec3,
    max: Vec3,
}

fn closest_point_on_triangle(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> Vec3 {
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
        let v = d1 / (d1 - d3).max(1e-18);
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
        let w = d2 / (d2 - d6).max(1e-18);
        return a + ac * w;
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6)).max(1e-18);
        return b + (c - b) * w;
    }
    let denom = (va + vb + vc).max(1e-18);
    let v = vb / denom;
    let w = vc / denom;
    a + ab * v + ac * w
}

/// Solves a 3×3 symmetric positive-definite linear system `A x = b`.
fn solve_3x3_spd(a: [[f64; 3]; 3], b: [f64; 3]) -> Option<Vec3> {
    let det = a[0][0] * (a[1][1] * a[2][2] - a[1][2] * a[2][1])
        - a[0][1] * (a[1][0] * a[2][2] - a[1][2] * a[2][0])
        + a[0][2] * (a[1][0] * a[2][1] - a[1][1] * a[2][0]);
    if !det.is_finite() || det.abs() < 1e-18 {
        return None;
    }
    let inv = 1.0 / det;
    let x = (b[0] * (a[1][1] * a[2][2] - a[1][2] * a[2][1])
        - a[0][1] * (b[1] * a[2][2] - a[1][2] * b[2])
        + a[0][2] * (b[1] * a[2][1] - a[1][1] * b[2]))
        * inv;
    let y = (a[0][0] * (b[1] * a[2][2] - a[1][2] * b[2])
        - b[0] * (a[1][0] * a[2][2] - a[1][2] * a[2][0])
        + a[0][2] * (a[1][0] * b[2] - b[1] * a[2][0]))
        * inv;
    let z = (a[0][0] * (a[1][1] * b[2] - b[1] * a[2][1])
        - a[0][1] * (a[1][0] * b[2] - b[1] * a[2][0])
        + b[0] * (a[1][0] * a[2][1] - a[1][1] * a[2][0]))
        * inv;
    if x.is_finite() && y.is_finite() && z.is_finite() {
        Some(Vec3::new(x, y, z))
    } else {
        None
    }
}

/// Applies Dual-Contouring QEF vertex placement onto a watertight Surface Nets mesh,
/// snapping sharp edges & corners to exact plane intersections with per-vertex fallback.
pub fn refine_remesh_dual_contouring_qef(src: &PolyMesh, out: &mut PolyMesh, h: f64) {
    if src.faces.is_empty() || out.verts.is_empty() || out.faces.is_empty() || h <= 1e-9 {
        return;
    }

    // 1. Collect source triangles and build a uniform spatial hash grid with cell size `cell = h`
    let mut tris = Vec::with_capacity(src.faces.len() * 2);
    let bb = src.aabb();
    let origin = bb.min - Vec3::new(2.0 * h, 2.0 * h, 2.0 * h);
    let span = (bb.max - bb.min) + Vec3::new(4.0 * h, 4.0 * h, 4.0 * h);
    let cell = h.max(1e-6);
    let nx = ((span.x / cell).ceil() as usize).clamp(1, 160);
    let ny = ((span.y / cell).ceil() as usize).clamp(1, 160);
    let nz = ((span.z / cell).ceil() as usize).clamp(1, 160);
    let step_x = span.x / nx as f64;
    let step_y = span.y / ny as f64;
    let step_z = span.z / nz as f64;
    let mut grid: Vec<Vec<usize>> = vec![Vec::new(); nx * ny * nz];

    for f in &src.faces {
        if f.verts.len() < 3 {
            continue;
        }
        let a = src.verts[f.verts[0]];
        for k in 1..(f.verts.len() - 1) {
            let b = src.verts[f.verts[k]];
            let c = src.verts[f.verts[k + 1]];
            let raw_n = (b - a).cross(c - a);
            let nl = raw_n.len();
            if nl < 1e-14 {
                continue;
            }
            let n = raw_n * (1.0 / nl);
            let tmin = Vec3::new(a.x.min(b.x).min(c.x), a.y.min(b.y).min(c.y), a.z.min(b.z).min(c.z));
            let tmax = Vec3::new(a.x.max(b.x).max(c.x), a.y.max(b.y).max(c.y), a.z.max(b.z).max(c.z));
            let ti = tris.len();
            tris.push(SrcTri {
                a,
                b,
                c,
                n,
                d: n.dot(a),
                min: tmin,
                max: tmax,
            });

            // Register triangle into overlapped spatial grid cells (with 1-cell search padding)
            let pad = 0.85 * h;
            let ix0 = (((tmin.x - pad - origin.x) / step_x).floor() as isize).clamp(0, nx as isize - 1) as usize;
            let ix1 = (((tmax.x + pad - origin.x) / step_x).floor() as isize).clamp(0, nx as isize - 1) as usize;
            let iy0 = (((tmin.y - pad - origin.y) / step_y).floor() as isize).clamp(0, ny as isize - 1) as usize;
            let iy1 = (((tmax.y + pad - origin.y) / step_y).floor() as isize).clamp(0, ny as isize - 1) as usize;
            let iz0 = (((tmin.z - pad - origin.z) / step_z).floor() as isize).clamp(0, nz as isize - 1) as usize;
            let iz1 = (((tmax.z + pad - origin.z) / step_z).floor() as isize).clamp(0, nz as isize - 1) as usize;
            for iz in iz0..=iz1 {
                for iy in iy0..=iy1 {
                    let base = (iz * ny + iy) * nx;
                    for ix in ix0..=ix1 {
                        grid[base + ix].push(ti);
                    }
                }
            }
        }
    }
    if tris.is_empty() {
        return;
    }

    // 2. Build vertex -> incident faces map, outward vertex normals, and original face normals for flip guard
    let mut vert_faces: Vec<Vec<usize>> = vec![Vec::new(); out.verts.len()];
    let mut orig_face_normals: Vec<Vec3> = Vec::with_capacity(out.faces.len());
    let mut vert_normals: Vec<Vec3> = vec![Vec3::ZERO; out.verts.len()];
    for (fi, f) in out.faces.iter().enumerate() {
        let fn_v = out.face_normal(fi);
        orig_face_normals.push(fn_v);
        for &vi in &f.verts {
            if vi < vert_faces.len() {
                vert_faces[vi].push(fi);
                vert_normals[vi] += fn_v;
            }
        }
    }
    for vn in &mut vert_normals {
        let l = vn.len();
        if l > 1e-12 {
            *vn = *vn * (1.0 / l);
        }
    }

    // 3. Solve regularized 3×3 QEF per output vertex within its dual cell, with fallback
    let search_r = 0.92 * h;
    let search_r2 = search_r * search_r;
    let clamp_half = 0.65 * h;

    for vi in 0..out.verts.len() {
        let p_sn = out.verts[vi];
        let ix = (((p_sn.x - origin.x) / step_x).floor() as isize).clamp(0, nx as isize - 1) as usize;
        let iy = (((p_sn.y - origin.y) / step_y).floor() as isize).clamp(0, ny as isize - 1) as usize;
        let iz = (((p_sn.z - origin.z) / step_z).floor() as isize).clamp(0, nz as isize - 1) as usize;
        let bucket = &grid[(iz * ny + iy) * nx + ix];
        if bucket.is_empty() {
            continue;
        }

        // Accumulate unique outward-aligned plane normals from nearby source triangles.
        // Filtering by `t.n.dot(v_norm) > -0.15` prevents thin plates (< 1 voxel) from mixing
        // opposite top/bottom walls into the same vertex QEF.
        let v_norm = vert_normals[vi];
        let mut planes: Vec<(Vec3, f64, f64)> = Vec::new(); // (normal, d, min_dist2)
        for &ti in bucket {
            let t = &tris[ti];
            if v_norm.len_sq() > 0.5 && t.n.dot(v_norm) < -0.15 {
                continue;
            }
            if p_sn.x < t.min.x - search_r
                || p_sn.x > t.max.x + search_r
                || p_sn.y < t.min.y - search_r
                || p_sn.y > t.max.y + search_r
                || p_sn.z < t.min.z - search_r
                || p_sn.z > t.max.z + search_r
            {
                continue;
            }
            let cp = closest_point_on_triangle(p_sn, t.a, t.b, t.c);
            let d2 = (cp - p_sn).len_sq();
            if d2 > search_r2 {
                continue;
            }
            // Merge near-coplanar samples (same normal & plane offset)
            if let Some(existing) = planes
                .iter_mut()
                .find(|(pn, pd, _)| pn.dot(t.n) > 0.999 && (*pd - t.d).abs() < 1e-4 * h)
            {
                if d2 < existing.2 {
                    existing.2 = d2;
                }
            } else {
                planes.push((t.n, t.d, d2));
            }
        }
        if planes.is_empty() {
            continue;
        }

        let mut a = [[0.0f64; 3]; 3];
        let mut b = [0.0f64; 3];
        for &(n, d, d2) in &planes {
            let w = 1.0 / (1.0 + d2 / (h * h));
            let nv = [n.x, n.y, n.z];
            for r in 0..3 {
                b[r] += w * d * nv[r];
                for c in 0..3 {
                    a[r][c] += w * nv[r] * nv[c];
                }
            }
        }
        let lambda = 1e-4 * (planes.len() as f64);
        a[0][0] += lambda;
        a[1][1] += lambda;
        a[2][2] += lambda;
        b[0] += lambda * p_sn.x;
        b[1] += lambda * p_sn.y;
        b[2] += lambda * p_sn.z;

        let Some(mut solved) = solve_3x3_spd(a, b) else {
            continue;
        };
        // Clamp within dual cell & source AABB
        solved.x = solved
            .x
            .clamp((p_sn.x - clamp_half).max(bb.min.x), (p_sn.x + clamp_half).min(bb.max.x));
        solved.y = solved
            .y
            .clamp((p_sn.y - clamp_half).max(bb.min.y), (p_sn.y + clamp_half).min(bb.max.y));
        solved.z = solved
            .z
            .clamp((p_sn.z - clamp_half).max(bb.min.z), (p_sn.z + clamp_half).min(bb.max.z));

        // Per-vertex normal-flip & area-collapse fallback guard (Prompt 31 D6)
        out.verts[vi] = solved;
        let mut valid = true;
        for &fi in &vert_faces[vi] {
            let orig_n = orig_face_normals[fi];
            if orig_n.len_sq() < 1e-12 {
                continue;
            }
            let new_n = out.face_normal(fi);
            if new_n.len_sq() < 1e-12 || new_n.dot(orig_n) <= 0.15 {
                valid = false;
                break;
            }
        }
        if !valid {
            out.verts[vi] = p_sn;
        }
    }

    // Preserve exact source volume when QEF vertex projection introduces a small (<2%) discretization drift
    let v_src = crate::invariants::MeshInvariants::compute(src).volume;
    let v_out = crate::invariants::MeshInvariants::compute(out).volume;
    if v_src > 1e-9 && v_out > 1e-9 {
        let rel = (v_out - v_src).abs() / v_src;
        if rel > 5e-4 && rel < 0.02 {
            let s = (v_src / v_out).cbrt();
            let c = out.aabb().center();
            for v in &mut out.verts {
                *v = c + (*v - c) * s;
            }
        }
    }
}
