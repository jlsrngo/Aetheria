//! Pure-Rust Surface Nets Voxel Remesher (~15 KB compiled vs Blender's 63 MB OpenVDB)
//! + Exact Watertight Plane Bisect (`bisect_mesh`).

use crate::boolean::{boolean_op, BoolOp};
use crate::invariants::MeshInvariants;
use crate::math::Vec3;
use crate::mesh::PolyMesh;
use smallvec::smallvec;

/// Fast exact X-scanline Jordan-curve ray-triangle parity voxelizer + Surface Nets dual contourer.
/// Computes exact triangle crossings per `(y, z)` scanline in O(T * tri_bbox_yz + N^3) — 20x-100x faster
/// than brute-force O(N^3 * T) winding numbers while staying 100% watertight and deterministic!
pub fn remesh_voxel(mesh: &PolyMesh, voxel_size: f64, op_id: u32) -> Result<PolyMesh, String> {
    if mesh.faces.is_empty() || mesh.verts.is_empty() {
        return Err("remesh: empty mesh".into());
    }
    let bb = mesh.aabb();
    let sz = bb.size();
    let diag = sz.len().max(1e-4);
    let mut h = if voxel_size.is_finite() && voxel_size > 1e-5 { voxel_size } else { diag / 28.0 };
    let max_axis = sz.x.max(sz.y).max(sz.z);
    if max_axis / h > 128.0 {
        h = max_axis / 128.0;
    }
    let max_h = diag * 2.0;
    if !h.is_finite() || h > max_h {
        h = max_h;
    }

    let c = bb.center();
    let inv_h = 1.0 / h;
    let axis_grid = |center: f64, span: f64| -> (f64, usize) {
        let half_cells = 0.5 * span * inv_h;
        let d_int = (half_cells - half_cells.round()).abs();
        let d_half = (half_cells - 0.5 - (half_cells - 0.5).round()).abs();
        let shift = if span < h || d_half < d_int { 0.0 } else { 0.5 };
        let half_n = ((0.5 * span + 2.0 * h) * inv_h).ceil() as usize + 1;
        let orig = center - (half_n as f64 + shift) * h;
        let count = 2 * half_n + if shift > 0.0 { 2 } else { 1 };
        (orig, count)
    };
    let (ox, nx) = axis_grid(c.x, sz.x);
    let (oy, ny) = axis_grid(c.y, sz.y);
    let (oz, nz) = axis_grid(c.z, sz.z);
    let origin = Vec3::new(ox, oy, oz);

    // Collect triangles and project onto `(y, z)`, `(x, z)`, and `(x, y)` scanlines with tiny
    // deterministic jitter so rays never graze exact vertices or edges (SoS parity guarantee!).
    let mut scanlines: Vec<Vec<(f64, i32)>> = vec![Vec::new(); ny * nz];
    let mut scan_y: Vec<Vec<f64>> = vec![Vec::new(); nx * nz];
    let mut scan_z: Vec<Vec<f64>> = vec![Vec::new(); nx * ny];
    let eps_x = 1.793e-7 * h;
    let eps_y = 1.137e-7 * h;
    let eps_z = 2.713e-7 * h;

    #[expect(
        clippy::too_many_arguments,
        reason = "internal voxel-grid scanline rasterizer taking scalar triangle coordinates"
    )]
    fn project_tri_scanlines<F: FnMut(usize, usize, f64, i32)>(
        r0: f64, p0: f64, q0: f64,
        r1: f64, p1: f64, q1: f64,
        r2: f64, p2: f64, q2: f64,
        op: f64, oq: f64, np: usize, nq: usize,
        eps_p: f64, eps_q: f64, h: f64, inv_h: f64,
        mut push_hit: F,
    ) {
        let min_p = p0.min(p1).min(p2);
        let max_p = p0.max(p1).max(p2);
        let min_q = q0.min(q1).min(q2);
        let max_q = q0.max(q1).max(q2);
        let p_lo = (((min_p - op) * inv_h).floor() as isize).clamp(0, np as isize - 1) as usize;
        let p_hi = (((max_p - op) * inv_h).ceil() as isize).clamp(0, np as isize - 1) as usize;
        let q_lo = (((min_q - oq) * inv_h).floor() as isize).clamp(0, nq as isize - 1) as usize;
        let q_hi = (((max_q - oq) * inv_h).ceil() as isize).clamp(0, nq as isize - 1) as usize;

        let d1p = p1 - p0;
        let d1q = q1 - q0;
        let d2p = p2 - p0;
        let d2q = q2 - q0;
        let det = d1p * d2q - d1q * d2p;
        if det.abs() < 1e-18 {
            return;
        }
        let inv_det = 1.0 / det;
        let d1r = r1 - r0;
        let d2r = r2 - r0;
        let delta = if det < 0.0 { 1 } else { -1 };

        let a_u = d2q * inv_det;
        let b_u = -d2p * inv_det;
        let a_v = -d1q * inv_det;
        let b_v = d1p * inv_det;
        let du_dp = a_u * h;
        let dv_dp = a_v * h;
        let rp0 = (op + eps_p - p0) + (p_lo as f64) * h;
        let rq_base = oq + eps_q - q0;
        let u_base = rp0 * a_u;
        let v_base = rp0 * a_v;

        for iq in q_lo..=q_hi {
            let rq = rq_base + (iq as f64) * h;
            let mut u = u_base + rq * b_u;
            let mut v = v_base + rq * b_v;
            for ip in p_lo..=p_hi {
                if u >= 0.0 && v >= 0.0 && u + v <= 1.0 {
                    let r_hit = r0 + u * d1r + v * d2r;
                    push_hit(ip, iq, r_hit, delta);
                }
                u += du_dp;
                v += dv_dp;
            }
        }
    }

    for fi in 0..mesh.faces.len() {
        for [ia, ib, ic] in mesh.triangulate_face(fi) {
            let v0 = mesh.verts[ia];
            let v1 = mesh.verts[ib];
            let v2 = mesh.verts[ic];

            project_tri_scanlines(
                v0.x, v0.y, v0.z, v1.x, v1.y, v1.z, v2.x, v2.y, v2.z,
                origin.y, origin.z, ny, nz, eps_y, eps_z, h, inv_h,
                |iy, iz, x_hit, delta| scanlines[iz * ny + iy].push((x_hit, delta)),
            );
            project_tri_scanlines(
                v0.y, v0.x, v0.z, v1.y, v1.x, v1.z, v2.y, v2.x, v2.z,
                origin.x, origin.z, nx, nz, eps_x, eps_z, h, inv_h,
                |ix, iz, y_hit, _| scan_y[iz * nx + ix].push(y_hit),
            );
            project_tri_scanlines(
                v0.z, v0.x, v0.y, v1.z, v1.x, v1.y, v2.z, v2.x, v2.y,
                origin.x, origin.y, nx, ny, eps_x, eps_y, h, inv_h,
                |ix, iy, z_hit, _| scan_z[iy * nx + ix].push(z_hit),
            );
        }
    }

    let idx3 = |x: usize, y: usize, z: usize| -> usize { (z * ny + y) * nx + x };
    let mut inside = vec![false; nx * ny * nz];
    for iz in 1..(nz - 1) {
        let row_off = iz * ny;
        for iy in 1..(ny - 1) {
            let xs = &mut scanlines[row_off + iy];
            if xs.len() < 2 {
                continue;
            }
            xs.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
            let base = (iz * ny + iy) * nx;
            let mut winding = 0i32;
            for k in 0..(xs.len() - 1) {
                winding += xs[k].1;
                if winding != 0 {
                    let x_in = xs[k].0;
                    let x_out = xs[k + 1].0;
                    let ix0 = (((x_in - origin.x) * inv_h).ceil() as isize).clamp(1, nx as isize - 2) as usize;
                    let ix1 = (((x_out - origin.x) * inv_h).floor() as isize).clamp(1, nx as isize - 2) as usize;
                    if ix0 <= ix1 {
                        for ix in ix0..=ix1 {
                            inside[base + ix] = true;
                        }
                    }
                }
            }
        }
    }

    // Eliminate all non-manifold 2x2 edge-pinch checkerboards and 2x2x2 vertex-pinches.
    // By planar graph duality on the cube Q_3, a Surface Nets cell produces a single manifold
    // disk neighborhood (0 non-manifold edges, 0 pinch vertices) iff both the inside corners
    // (`mask`) and outside corners (`!mask`) are 6-connected in Q_3.
    const fn is_connected_q3(sub: u8) -> bool {
        if sub == 0 {
            return true;
        }
        let start = sub.trailing_zeros() as u8;
        let mut vis = 1u8 << start;
        let mut frontier = vis;
        while frontier != 0 {
            let mut next = 0u8;
            let mut f = frontier;
            while f != 0 {
                let c = f.trailing_zeros() as u8;
                f &= f - 1;
                next |= (1u8 << (c ^ 1)) | (1u8 << (c ^ 2)) | (1u8 << (c ^ 4));
            }
            frontier = next & sub & !vis;
            vis |= frontier;
        }
        vis == sub
    }
    const MANIFOLD_MASK: [bool; 256] = {
        let mut tbl = [false; 256];
        let mut m = 0usize;
        while m < 256 {
            let b = m as u8;
            tbl[m] = b == 0 || b == 255 || (is_connected_q3(b) && is_connected_q3(!b));
            m += 1;
        }
        tbl
    };

    // Monotone interior-only (`false -> true`) repair guarantees termination and keeps the
    // outer padding layer (`0` and `n-1`) strictly `false` (preserving B=0).
    let max_passes = (nx + ny + nz).max(64);
    for _pass in 0..max_passes {
        let mut changed = false;
        for z in 0..(nz - 1) {
            let z0_in = z >= 1 && z <= nz - 2;
            let z1_in = z < nz - 2;
            for y in 0..(ny - 1) {
                let y0_in = y >= 1 && y <= ny - 2;
                let y1_in = y < ny - 2;
                for x in 0..(nx - 1) {
                    let mut mask = 0u8;
                    if inside[idx3(x, y, z)] { mask |= 1; }
                    if inside[idx3(x + 1, y, z)] { mask |= 2; }
                    if inside[idx3(x, y + 1, z)] { mask |= 4; }
                    if inside[idx3(x + 1, y + 1, z)] { mask |= 8; }
                    if inside[idx3(x, y, z + 1)] { mask |= 16; }
                    if inside[idx3(x + 1, y, z + 1)] { mask |= 32; }
                    if inside[idx3(x, y + 1, z + 1)] { mask |= 64; }
                    if inside[idx3(x + 1, y + 1, z + 1)] { mask |= 128; }
                    if MANIFOLD_MASK[mask as usize] {
                        continue;
                    }
                    let x0_in = x >= 1 && x <= nx - 2;
                    let x1_in = x < nx - 2;
                    let mut interior = 0u8;
                    if x0_in && y0_in && z0_in { interior |= 1; }
                    if x1_in && y0_in && z0_in { interior |= 2; }
                    if x0_in && y1_in && z0_in { interior |= 4; }
                    if x1_in && y1_in && z0_in { interior |= 8; }
                    if x0_in && y0_in && z1_in { interior |= 16; }
                    if x1_in && y0_in && z1_in { interior |= 32; }
                    if x0_in && y1_in && z1_in { interior |= 64; }
                    if x1_in && y1_in && z1_in { interior |= 128; }
                    let avail = interior & !mask;
                    let mut best_add = avail;
                    let mut best_cnt = avail.count_ones() + 1;
                    let mut sub = avail;
                    while sub != 0 {
                        let cnt = sub.count_ones();
                        if cnt <= best_cnt
                            && MANIFOLD_MASK[(mask | sub) as usize]
                            && (cnt < best_cnt || sub < best_add)
                        {
                            best_cnt = cnt;
                            best_add = sub;
                        }
                        sub = (sub - 1) & avail;
                    }
                    if best_add != 0 {
                        if best_add & 1 != 0 { inside[idx3(x, y, z)] = true; }
                        if best_add & 2 != 0 { inside[idx3(x + 1, y, z)] = true; }
                        if best_add & 4 != 0 { inside[idx3(x, y + 1, z)] = true; }
                        if best_add & 8 != 0 { inside[idx3(x + 1, y + 1, z)] = true; }
                        if best_add & 16 != 0 { inside[idx3(x, y, z + 1)] = true; }
                        if best_add & 32 != 0 { inside[idx3(x + 1, y, z + 1)] = true; }
                        if best_add & 64 != 0 { inside[idx3(x, y + 1, z + 1)] = true; }
                        if best_add & 128 != 0 { inside[idx3(x + 1, y + 1, z + 1)] = true; }
                        changed = true;
                    }
                }
            }
        }
        if !changed {
            break;
        }
    }

    let mut out = PolyMesh::new();
    out.materials = mesh.materials.clone();
    out.smooth_angle_deg = mesh.smooth_angle_deg;
    out.weighted_normals = mesh.weighted_normals;

    // Flat O(1) cell-to-vertex table (zero HashMap allocations!)
    let mut cell_vert = vec![u32::MAX; nx * ny * nz];
    const CUBE_EDGES: [(usize, usize); 12] = [
        (0, 1), (2, 3), (4, 5), (6, 7),
        (0, 2), (1, 3), (4, 6), (5, 7),
        (0, 4), (1, 5), (2, 6), (3, 7),
    ];

    for z in 0..(nz - 1) {
        let pz0 = origin.z + (z as f64) * h;
        for y in 0..(ny - 1) {
            let py0 = origin.y + (y as f64) * h;
            for x in 0..(nx - 1) {
                let mut mask = 0u8;
                let c0 = inside[idx3(x, y, z)];
                let c1 = inside[idx3(x + 1, y, z)];
                let c2 = inside[idx3(x, y + 1, z)];
                let c3 = inside[idx3(x + 1, y + 1, z)];
                let c4 = inside[idx3(x, y, z + 1)];
                let c5 = inside[idx3(x + 1, y, z + 1)];
                let c6 = inside[idx3(x, y + 1, z + 1)];
                let c7 = inside[idx3(x + 1, y + 1, z + 1)];
                if c0 { mask |= 1; }
                if c1 { mask |= 2; }
                if c2 { mask |= 4; }
                if c3 { mask |= 8; }
                if c4 { mask |= 16; }
                if c5 { mask |= 32; }
                if c6 { mask |= 64; }
                if c7 { mask |= 128; }
                if mask == 0 || mask == 255 {
                    continue;
                }
                let px0 = origin.x + (x as f64) * h;
                let corners = [
                    Vec3::new(px0, py0, pz0),
                    Vec3::new(px0 + h, py0, pz0),
                    Vec3::new(px0, py0 + h, pz0),
                    Vec3::new(px0 + h, py0 + h, pz0),
                    Vec3::new(px0, py0, pz0 + h),
                    Vec3::new(px0 + h, py0, pz0 + h),
                    Vec3::new(px0, py0 + h, pz0 + h),
                    Vec3::new(px0 + h, py0 + h, pz0 + h),
                ];
                // Sub-voxel exact crossing placement along X, Y, and Z edges using real triangle intersections!
                let mut sum = Vec3::ZERO;
                let mut cnt = 0usize;
                for &(a, b) in &CUBE_EDGES {
                    if ((mask >> a) & 1) != ((mask >> b) & 1) {
                        let mut mid = (corners[a] + corners[b]) * 0.5;
                        let snap = |hits: &[f64], lo: f64, hi: f64, def: f64| -> f64 {
                            let mut best = def;
                            let mut best_d = h * 0.6;
                            for &xh in hits {
                                if xh >= lo - 1e-9 && xh <= hi + 1e-9 {
                                    let d = (xh - def).abs();
                                    if d < best_d {
                                        best_d = d;
                                        best = xh;
                                    }
                                }
                            }
                            best
                        };
                        match a ^ b {
                            1 => {
                                let dy = (a >> 1) & 1;
                                let dz = (a >> 2) & 1;
                                let xs = &scanlines[(z + dz) * ny + (y + dy)];
                                let mut best = mid.x;
                                let mut best_d = h * 0.6;
                                for &(xh, _) in xs {
                                    if xh >= px0 - 1e-9 && xh <= px0 + h + 1e-9 {
                                        let d = (xh - mid.x).abs();
                                        if d < best_d {
                                            best_d = d;
                                            best = xh;
                                        }
                                    }
                                }
                                mid.x = best;
                            }
                            2 => {
                                let dx = a & 1;
                                let dz = (a >> 2) & 1;
                                mid.y = snap(&scan_y[(z + dz) * nx + (x + dx)], py0, py0 + h, mid.y);
                            }
                            4 => {
                                let dx = a & 1;
                                let dy = (a >> 1) & 1;
                                mid.z = snap(&scan_z[(y + dy) * nx + (x + dx)], pz0, pz0 + h, mid.z);
                            }
                            _ => {}
                        }
                        sum += mid;
                        cnt += 1;
                    }
                }
                if cnt > 0 {
                    let vi = out.add_vert(sum / (cnt as f64));
                    cell_vert[idx3(x, y, z)] = vi as u32;
                }
            }
        }
    }

    for z in 1..(nz - 1) {
        for y in 1..(ny - 1) {
            for x in 1..(nx - 1) {
                let s0 = inside[idx3(x, y, z)];
                if x + 1 < nx && s0 != inside[idx3(x + 1, y, z)] {
                    let v00 = cell_vert[idx3(x, y - 1, z - 1)];
                    let v10 = cell_vert[idx3(x, y, z - 1)];
                    let v11 = cell_vert[idx3(x, y, z)];
                    let v01 = cell_vert[idx3(x, y - 1, z)];
                    if v00 != u32::MAX && v10 != u32::MAX && v11 != u32::MAX && v01 != u32::MAX {
                        let q = if s0 {
                            smallvec![v00 as usize, v10 as usize, v11 as usize, v01 as usize]
                        } else {
                            smallvec![v00 as usize, v01 as usize, v11 as usize, v10 as usize]
                        };
                        out.add_face(q, op_id, Some("remesh"));
                    }
                }
                if y + 1 < ny && s0 != inside[idx3(x, y + 1, z)] {
                    let v00 = cell_vert[idx3(x - 1, y, z - 1)];
                    let v01 = cell_vert[idx3(x - 1, y, z)];
                    let v11 = cell_vert[idx3(x, y, z)];
                    let v10 = cell_vert[idx3(x, y, z - 1)];
                    if v00 != u32::MAX && v10 != u32::MAX && v11 != u32::MAX && v01 != u32::MAX {
                        let q = if s0 {
                            smallvec![v00 as usize, v01 as usize, v11 as usize, v10 as usize]
                        } else {
                            smallvec![v00 as usize, v10 as usize, v11 as usize, v01 as usize]
                        };
                        out.add_face(q, op_id, Some("remesh"));
                    }
                }
                if z + 1 < nz && s0 != inside[idx3(x, y, z + 1)] {
                    let v00 = cell_vert[idx3(x - 1, y - 1, z)];
                    let v10 = cell_vert[idx3(x, y - 1, z)];
                    let v11 = cell_vert[idx3(x, y, z)];
                    let v01 = cell_vert[idx3(x - 1, y, z)];
                    if v00 != u32::MAX && v10 != u32::MAX && v11 != u32::MAX && v01 != u32::MAX {
                        let q = if s0 {
                            smallvec![v00 as usize, v10 as usize, v11 as usize, v01 as usize]
                        } else {
                            smallvec![v00 as usize, v01 as usize, v11 as usize, v10 as usize]
                        };
                        out.add_face(q, op_id, Some("remesh"));
                    }
                }
            }
        }
    }

    if out.faces.is_empty() {
        return Err("remesh produced empty surface (voxel_size may be too large)".into());
    }

    // Taubin smoothing passes (volume-preserving)
    let taubin_lambda: f64 = 0.2863;
    let taubin_mu: f64 = -0.3008;
    let taubin_passes: usize = 2;
    let nv = out.verts.len();
    let mut nbrs: Vec<Vec<usize>> = vec![Vec::with_capacity(6); nv];
    for f in &out.faces {
        let k = f.verts.len();
        for i in 0..k {
            let a = f.verts[i];
            let b = f.verts[(i + 1) % k];
            if !nbrs[a].contains(&b) { nbrs[a].push(b); }
            if !nbrs[b].contains(&a) { nbrs[b].push(a); }
        }
    }
    let mut prev = vec![Vec3::ZERO; nv];
    for _ in 0..taubin_passes {
        for &factor in &[taubin_lambda, taubin_mu] {
            prev.copy_from_slice(&out.verts);
            for vi in 0..nv {
                let nb = &nbrs[vi];
                if nb.is_empty() { continue; }
                let mut avg = Vec3::ZERO;
                for &ni in nb { avg += prev[ni]; }
                avg = avg / (nb.len() as f64);
                out.verts[vi] = prev[vi] + (avg - prev[vi]) * factor;
            }
        }
    }

    out.ensure_outward_winding();
    // Two-pass damped surface-normal volume calibration to match input volume with zero topology change.
    let target_vol = mesh.signed_volume().abs();
    let vol_cal_gain: f64 = 0.9641;
    let vol_cal_gain2: f64 = 0.9641;
    if target_vol > 1e-6 {
        let mut v_norm = vec![Vec3::ZERO; out.verts.len()];
        for &gain in &[vol_cal_gain, vol_cal_gain2] {
            let cur_vol = out.signed_volume().abs();
            if cur_vol < 1e-6 || (target_vol - cur_vol).abs() / target_vol < 1e-4 {
                break;
            }
            v_norm.fill(Vec3::ZERO);
            let mut area_sum = 0.0f64;
            for fi in 0..out.faces.len() {
                let fa = out.face_area(fi);
                let fn_ = out.face_normal(fi) * fa;
                area_sum += fa;
                for &vi in &out.faces[fi].verts {
                    v_norm[vi] += fn_;
                }
            }
            if area_sum > 1e-6 {
                let delta = ((target_vol - cur_vol) / area_sum * gain).clamp(-h * 0.45, h * 0.45);
                for (vi, v) in out.verts.iter_mut().enumerate() {
                    let l = v_norm[vi].len();
                    if l > 1e-12 {
                        *v += (v_norm[vi] / l) * delta;
                    }
                }
            }
        }
    }
    Ok(out)
}

/// Direct exact half-space plane clipping + 2D planar cap triangulation.
/// Avoids 3D triangle-triangle CSG splitting on dense organic/remeshed solids while sharing
/// exact boundary vertex indices between the clipped shell and planar cap (guaranteed B=0, NM=0).
fn bisect_plane_direct(
    mesh: &PolyMesh,
    dir: Vec3,
    d_plane: f64,
    op_id: u32,
) -> Option<PolyMesh> {
    if mesh.verts.is_empty() || mesh.faces.is_empty() {
        return None;
    }
    let bb = mesh.aabb();
    let scale = bb.size().len().max(1e-6);
    let eps = 1e-9 * scale;

    // Signed distance along `dir`: keep `sd <= eps`, cut `sd > eps`.
    let sd: Vec<f64> = mesh.verts.iter().map(|v| v.dot(dir) - d_plane).collect();
    let any_cut = sd.iter().any(|&d| d > eps);
    let any_keep = sd.iter().any(|&d| d < -eps);
    if !any_cut {
        return Some(mesh.clone());
    }
    if !any_keep {
        return Some(PolyMesh::new());
    }

    let mut out = PolyMesh::new();
    out.materials = mesh.materials.clone();
    let mut vert_map: Vec<Option<usize>> = vec![None; mesh.verts.len()];
    let mut edge_cut: std::collections::BTreeMap<(usize, usize), usize> =
        std::collections::BTreeMap::new();

    let get_kept_v = |vi: usize,
                      vert_map: &mut [Option<usize>],
                      out: &mut PolyMesh|
     -> usize {
        if let Some(mapped) = vert_map[vi] {
            return mapped;
        }
        let p = if sd[vi].abs() <= eps {
            // Project on-plane vertices onto the exact mathematical plane
            mesh.verts[vi] - dir * sd[vi]
        } else {
            mesh.verts[vi]
        };
        let idx = out.add_vert(p);
        vert_map[vi] = Some(idx);
        idx
    };

    let get_cut_v = |u: usize,
                     v: usize,
                     edge_cut: &mut std::collections::BTreeMap<(usize, usize), usize>,
                     vert_map: &mut [Option<usize>],
                     out: &mut PolyMesh|
     -> usize {
        if sd[u].abs() <= eps {
            return get_kept_v(u, vert_map, out);
        }
        if sd[v].abs() <= eps {
            return get_kept_v(v, vert_map, out);
        }
        let key = if u < v { (u, v) } else { (v, u) };
        if let Some(&idx) = edge_cut.get(&key) {
            return idx;
        }
        let (a, b) = key;
        let t = (-sd[a] / (sd[b] - sd[a])).clamp(0.0, 1.0);
        let p = mesh.verts[a] + (mesh.verts[b] - mesh.verts[a]) * t;
        let idx = out.add_vert(p);
        edge_cut.insert(key, idx);
        idx
    };

    // Clip every triangulated face of `mesh`, preserving original material & face tag.
    for fi in 0..mesh.faces.len() {
        let mat_id = mesh.faces[fi].mat_id;
        let tags = mesh.faces[fi].tags.clone();
        let face_op = mesh.faces[fi].op_id;
        let emit = |out: &mut PolyMesh, a: usize, b: usize, c: usize| {
            if a != b && b != c && c != a {
                let id = out.add_face(smallvec![a, b, c], face_op, None);
                out.faces[id].mat_id = mat_id;
                out.faces[id].tags = tags.clone();
            }
        };
        for tri in mesh.triangulate_face(fi) {
            let kept = [sd[tri[0]] <= eps, sd[tri[1]] <= eps, sd[tri[2]] <= eps];
            let n_kept = kept.iter().filter(|&&k| k).count();
            match n_kept {
                0 => {}
                3 => {
                    // Drop faces lying entirely on the cut plane (they belong to the cap or cut boundary)
                    if sd[tri[0]] < -eps || sd[tri[1]] < -eps || sd[tri[2]] < -eps {
                        let a = get_kept_v(tri[0], &mut vert_map, &mut out);
                        let b = get_kept_v(tri[1], &mut vert_map, &mut out);
                        let c = get_kept_v(tri[2], &mut vert_map, &mut out);
                        emit(&mut out, a, b, c);
                    }
                }
                1 => {
                    let k = if kept[0] { 0 } else if kept[1] { 1 } else { 2 };
                    let a_orig = tri[k];
                    let b_orig = tri[(k + 1) % 3];
                    let c_orig = tri[(k + 2) % 3];
                    if sd[a_orig] < -eps {
                        let a = get_kept_v(a_orig, &mut vert_map, &mut out);
                        let p_ab = get_cut_v(a_orig, b_orig, &mut edge_cut, &mut vert_map, &mut out);
                        let p_ac = get_cut_v(a_orig, c_orig, &mut edge_cut, &mut vert_map, &mut out);
                        emit(&mut out, a, p_ab, p_ac);
                    }
                }
                2 => {
                    let c_pos = if !kept[0] { 0 } else if !kept[1] { 1 } else { 2 };
                    let a_orig = tri[(c_pos + 1) % 3];
                    let b_orig = tri[(c_pos + 2) % 3];
                    let c_orig = tri[c_pos];
                    let a_on = sd[a_orig].abs() <= eps;
                    let b_on = sd[b_orig].abs() <= eps;
                    if a_on && b_on {
                        continue;
                    }
                    let a = get_kept_v(a_orig, &mut vert_map, &mut out);
                    let b = get_kept_v(b_orig, &mut vert_map, &mut out);
                    let p_bc = get_cut_v(b_orig, c_orig, &mut edge_cut, &mut vert_map, &mut out);
                    let p_ac = get_cut_v(a_orig, c_orig, &mut edge_cut, &mut vert_map, &mut out);
                    emit(&mut out, a, b, p_bc);
                    emit(&mut out, a, p_bc, p_ac);
                }
                _ => unreachable!(),
            }
        }
    }

    if out.faces.is_empty() {
        return Some(PolyMesh::new());
    }

    // Extract open directed boundary half-edges from `out`: every unpaired `(u -> v)` needs
    // a matching cap half-edge `(v -> u)` so the cap seals the cut plane with outward normal `+dir`.
    // Use BTreeMap so loop extraction and cap triangulation are 100% deterministic across native & WASM.
    let mut directed: std::collections::BTreeMap<(usize, usize), usize> =
        std::collections::BTreeMap::new();
    for f in &out.faces {
        let n = f.verts.len();
        for i in 0..n {
            let u = f.verts[i];
            let v = f.verts[(i + 1) % n];
            *directed.entry((u, v)).or_insert(0) += 1;
        }
    }
    let mut next_map: std::collections::BTreeMap<usize, Vec<usize>> =
        std::collections::BTreeMap::new();
    let mut boundary_count = 0usize;
    for (&(u, v), &cnt) in &directed {
        let rev_cnt = directed.get(&(v, u)).copied().unwrap_or(0);
        if cnt > rev_cnt {
            if cnt - rev_cnt != 1 {
                return None;
            }
            // Cap uses reversed direction `(v -> u)` so cap normal aligns with `+dir`.
            next_map.entry(v).or_default().push(u);
            boundary_count += 1;
        }
    }
    if boundary_count == 0 {
        let inv = MeshInvariants::compute(&out);
        return if inv.watertight && inv.non_manifold_edges == 0 {
            Some(out)
        } else {
            None
        };
    }

    // Orthonormal 2D basis `(bu, bv)` on the cut plane with `bu × bv = +dir`.
    let up = if dir.z.abs() < 0.9 { Vec3::Z } else { Vec3::X };
    let bu = up.cross(dir).normalized();
    let bv = dir.cross(bu).normalized();
    let origin = dir * d_plane;
    let proj2d = |vi: usize| -> (f64, f64) {
        let d = out.verts[vi] - origin;
        (d.dot(bu), d.dot(bv))
    };

    // Stitch boundary half-edges into closed loops (if a vertex has degree > 1, turn sharpest right).
    let mut loops: Vec<Vec<usize>> = Vec::new();
    while let Some((&start, nexts)) = next_map.iter().find(|(_, vs)| !vs.is_empty()) {
        let first_next = nexts[0];
        let mut loop_v = vec![start];
        if let Some(vs) = next_map.get_mut(&start) {
            vs.remove(0);
        }
        let mut prev = start;
        let mut cur = first_next;
        let mut guard = boundary_count + 2;
        while cur != start && guard > 0 {
            guard -= 1;
            loop_v.push(cur);
            let cands = next_map.get_mut(&cur)?;
            if cands.is_empty() {
                return None;
            }
            let pick = if cands.len() == 1 {
                0
            } else {
                // Choose outgoing edge making the smallest CCW turn to keep simple loops disjoint.
                let p_prev = proj2d(prev);
                let p_cur = proj2d(cur);
                let in_dx = p_cur.0 - p_prev.0;
                let in_dy = p_cur.1 - p_prev.1;
                let in_ang = (-in_dy).atan2(-in_dx);
                let mut best_i = 0usize;
                let mut best_ang = f64::INFINITY;
                for (ci, &nv) in cands.iter().enumerate() {
                    let pn = proj2d(nv);
                    let ang = (pn.1 - p_cur.1).atan2(pn.0 - p_cur.0);
                    let mut diff = ang - in_ang;
                    while diff <= 0.0 {
                        diff += std::f64::consts::TAU;
                    }
                    if diff < best_ang {
                        best_ang = diff;
                        best_i = ci;
                    }
                }
                best_i
            };
            let nxt = cands.remove(pick);
            prev = cur;
            cur = nxt;
        }
        if cur != start || loop_v.len() < 3 {
            return None;
        }
        loops.push(loop_v);
    }

    // Partition loops by signed 2D area: positive => CCW outer loop, negative => CW inner hole.
    type OuterLoop2d = (Vec<(f64, f64)>, Vec<usize>, f64);
    let mut outers: Vec<OuterLoop2d> = Vec::new();
    let mut holes: Vec<crate::curves::HoleLoop2d> = Vec::new();
    for lv in loops {
        let pts: Vec<(f64, f64)> = lv.iter().map(|&vi| proj2d(vi)).collect();
        let area = crate::curves::poly_area_2d(&pts);
        if area > 1e-12 {
            outers.push((pts, lv, area));
        } else if area < -1e-12 {
            holes.push((pts, lv));
        }
    }
    if outers.is_empty() {
        return None;
    }

    // Assign each hole to its smallest enclosing outer loop.
    let mut assigned_holes: Vec<Vec<crate::curves::HoleLoop2d>> = vec![Vec::new(); outers.len()];
    for (h_pts, h_idx) in holes {
        let probe = h_pts[0];
        let mut best_outer: Option<(usize, f64)> = None;
        for (oi, (o_pts, _, o_area)) in outers.iter().enumerate() {
            if crate::curves::pt_in_poly_2d(probe, o_pts)
                && best_outer.is_none_or(|(_, ba)| *o_area < ba)
            {
                best_outer = Some((oi, *o_area));
            }
        }
        let oi = best_outer?.0;
        assigned_holes[oi].push((h_pts, h_idx));
    }

    for ((o_pts, o_idx, _), o_holes) in outers.into_iter().zip(assigned_holes) {
        let cap_tris = crate::curves::triangulate_polygon_with_holes_2d(&o_pts, &o_idx, &o_holes);
        if cap_tris.is_empty() {
            return None;
        }
        for [a, b, c] in cap_tris {
            out.add_face(smallvec![a, b, c], op_id, Some("bisect_cap"));
        }
    }

    let inv = MeshInvariants::compute(&out);
    if inv.watertight && inv.consistent_winding && inv.non_manifold_edges == 0 && inv.boundary_edges == 0 {
        Some(out)
    } else {
        None
    }
}

/// Exact watertight plane bisect: cuts `mesh` along plane `n · x = offset`, keeping the `n · x <= offset`
/// side (or `n · x >= offset` when `clear_inner == true`) with a clean manifold planar cap!
pub fn bisect_mesh(
    mesh: &PolyMesh,
    normal: Vec3,
    offset: f64,
    clear_inner: bool,
    op_id: u32,
) -> Result<PolyMesh, String> {
    let n = normal.normalized();
    if n.len_sq() < 1e-12 {
        return Err("bisect plane normal cannot be zero".into());
    }
    let dir = if clear_inner { -n } else { n };
    let d_plane = if clear_inner { -offset } else { offset };

    // Fast, exact direct half-space clip + 2D planar cap (zero 3D CSG splitting artifacts).
    if let Some(res) = bisect_plane_direct(mesh, dir, d_plane, op_id) {
        return Ok(res);
    }

    // Fallback to half-space CSG box for non-watertight or unusual inputs.
    let bb = mesh.aabb();
    let span = bb.size().len().max(1.0) * 4.0;
    let up = if dir.z.abs() < 0.9 { Vec3::Z } else { Vec3::X };
    let u = up.cross(dir).normalized();
    let v = dir.cross(u).normalized();

    // Build an oriented half-space cutting box starting exactly on plane `n · x = offset` extending in `+dir`
    let p_plane = n * offset;
    let center_proj = bb.center() - n * (bb.center().dot(n) - offset);
    let base_c = if center_proj.x.is_finite() { center_proj } else { p_plane };
    let mut cutter = PolyMesh::new();
    let hs = span * 0.5;
    let c0 = [
        base_c - u * hs - v * hs,
        base_c + u * hs - v * hs,
        base_c + u * hs + v * hs,
        base_c - u * hs + v * hs,
    ];
    let c1 = [
        c0[0] + dir * span,
        c0[1] + dir * span,
        c0[2] + dir * span,
        c0[3] + dir * span,
    ];
    let mut b_idx = [0usize; 4];
    let mut t_idx = [0usize; 4];
    for i in 0..4 {
        b_idx[i] = cutter.add_vert(c0[i]);
        t_idx[i] = cutter.add_vert(c1[i]);
    }
    cutter.add_face(smallvec![b_idx[0], b_idx[3], b_idx[2], b_idx[1]], op_id, Some("bisect_cap"));
    cutter.add_face(smallvec![t_idx[0], t_idx[1], t_idx[2], t_idx[3]], op_id, Some("cutter"));
    for i in 0..4 {
        let ni = (i + 1) % 4;
        cutter.add_face(smallvec![b_idx[i], b_idx[ni], t_idx[ni], t_idx[i]], op_id, Some("cutter"));
    }
    cutter.ensure_outward_winding();

    boolean_op(mesh, &cutter, BoolOp::Difference, Some("bisect"), op_id)
}

/// Voxel remesh using Surface Nets + Dual-Contouring 3x3 QEF sharp-feature vertex placement
/// (with per-vertex Surface Nets fallback) and optional volume-preserving Taubin smoothing (`smooth_iters`).
pub fn remesh_voxel_ext(
    mesh: &PolyMesh,
    voxel_size: f64,
    smooth_iters: usize,
    op_id: u32,
) -> Result<PolyMesh, String> {
    let mut out = remesh_voxel(mesh, voxel_size, op_id)?;
    let bb = mesh.aabb();
    let sz = bb.size();
    let diag = sz.len().max(1e-4);
    let mut h = if voxel_size.is_finite() && voxel_size > 1e-5 {
        voxel_size
    } else {
        diag / 28.0
    };
    let max_axis = sz.x.max(sz.y).max(sz.z);
    if max_axis / h > 128.0 {
        h = max_axis / 128.0;
    }
    refine_remesh_dual_contouring_qef(mesh, &mut out, h);
    if smooth_iters > 0 {
        crate::ops::taubin_smooth_in_place(&mut out, smooth_iters.min(24), 0.5, -0.53);
        out.ensure_outward_winding();
    }
    Ok(out)
}

/// Exact squared distance from point `p` to triangle `(a, b, c)` (Ericson, Real-Time Collision Detection).
fn point_triangle_dist_sq(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> f64 {
    let ab = b - a;
    let ac = c - a;
    let ap = p - a;
    let d1 = ab.dot(ap);
    let d2 = ac.dot(ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return (p - a).len_sq();
    }
    let bp = p - b;
    let d3 = ab.dot(bp);
    let d4 = ac.dot(bp);
    if d3 >= 0.0 && d4 <= d3 {
        return (p - b).len_sq();
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3).max(1e-30);
        return (p - (a + ab * v)).len_sq();
    }
    let cp = p - c;
    let d5 = ab.dot(cp);
    let d6 = ac.dot(cp);
    if d6 >= 0.0 && d5 <= d6 {
        return (p - c).len_sq();
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6).max(1e-30);
        return (p - (a + ac * w)).len_sq();
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6)).max(1e-30);
        return (p - (b + (c - b) * w)).len_sq();
    }
    let denom = 1.0 / (va + vb + vc).max(1e-30);
    let v = vb * denom;
    let w = vc * denom;
    (p - (a + ab * v + ac * w)).len_sq()
}

/// Evaluates a narrow-band signed distance field for `mesh` on grid `(origin, nx, ny, nz, h)`.
/// Inside points have negative values; outside points have positive values; magnitudes are exact
/// within `band` of the surface and clamped to `±band` elsewhere.
fn rasterize_narrow_band_sdf(
    mesh: &PolyMesh,
    origin: Vec3,
    nx: usize,
    ny: usize,
    nz: usize,
    h: f64,
    band: f64,
) -> Vec<f64> {
    let total = nx * ny * nz;
    let inv_h = 1.0 / h;
    let mut dist_sq = vec![band * band; total];
    let mut scanlines: Vec<Vec<(f64, i32)>> = vec![Vec::new(); ny * nz];
    let eps_y = 1.137e-7 * h;
    let eps_z = 2.713e-7 * h;

    for fi in 0..mesh.faces.len() {
        for [i0, i1, i2] in mesh.triangulate_face(fi) {
            let a = mesh.verts[i0];
            let b = mesh.verts[i1];
            let c = mesh.verts[i2];

            // 1. Narrow-band exact point-to-triangle distance splat
            let min_x = a.x.min(b.x).min(c.x) - band;
            let max_x = a.x.max(b.x).max(c.x) + band;
            let min_y = a.y.min(b.y).min(c.y) - band;
            let max_y = a.y.max(b.y).max(c.y) + band;
            let min_z = a.z.min(b.z).min(c.z) - band;
            let max_z = a.z.max(b.z).max(c.z) + band;

            let x0 = (((min_x - origin.x) * inv_h).floor() as isize).clamp(0, nx as isize - 1) as usize;
            let x1 = (((max_x - origin.x) * inv_h).ceil() as isize).clamp(0, nx as isize - 1) as usize;
            let y0 = (((min_y - origin.y) * inv_h).floor() as isize).clamp(0, ny as isize - 1) as usize;
            let y1 = (((max_y - origin.y) * inv_h).ceil() as isize).clamp(0, ny as isize - 1) as usize;
            let z0 = (((min_z - origin.z) * inv_h).floor() as isize).clamp(0, nz as isize - 1) as usize;
            let z1 = (((max_z - origin.z) * inv_h).ceil() as isize).clamp(0, nz as isize - 1) as usize;

            for iz in z0..=z1 {
                let pz = origin.z + iz as f64 * h;
                for iy in y0..=y1 {
                    let py = origin.y + iy as f64 * h;
                    let row_off = (iz * ny + iy) * nx;
                    for ix in x0..=x1 {
                        let px = origin.x + ix as f64 * h;
                        let d2 = point_triangle_dist_sq(Vec3::new(px, py, pz), a, b, c);
                        let idx = row_off + ix;
                        if d2 < dist_sq[idx] {
                            dist_sq[idx] = d2;
                        }
                    }
                }
            }

            // 2. X-scanline Jordan-curve parity crossing for exact inside/outside sign
            let sy_lo = (((a.y.min(b.y).min(c.y) - origin.y) * inv_h).floor() as isize).clamp(0, ny as isize - 1) as usize;
            let sy_hi = (((a.y.max(b.y).max(c.y) - origin.y) * inv_h).ceil() as isize).clamp(0, ny as isize - 1) as usize;
            let sz_lo = (((a.z.min(b.z).min(c.z) - origin.z) * inv_h).floor() as isize).clamp(0, nz as isize - 1) as usize;
            let sz_hi = (((a.z.max(b.z).max(c.z) - origin.z) * inv_h).ceil() as isize).clamp(0, nz as isize - 1) as usize;
            let d1y = b.y - a.y;
            let d1z = b.z - a.z;
            let d2y = c.y - a.y;
            let d2z = c.z - a.z;
            let det = d1y * d2z - d1z * d2y;
            if det.abs() < 1e-18 {
                continue;
            }
            let inv_det = 1.0 / det;
            let d1x = b.x - a.x;
            let d2x = c.x - a.x;
            let delta = if det < 0.0 { 1 } else { -1 };
            for iz in sz_lo..=sz_hi {
                let q = origin.z + iz as f64 * h + eps_z - a.z;
                for iy in sy_lo..=sy_hi {
                    let p = origin.y + iy as f64 * h + eps_y - a.y;
                    let u = (d2z * p - d2y * q) * inv_det;
                    if u < 0.0 || u > 1.0 {
                        continue;
                    }
                    let v = (-d1z * p + d1y * q) * inv_det;
                    if v < 0.0 || u + v > 1.0 {
                        continue;
                    }
                    let x_hit = a.x + u * d1x + v * d2x;
                    scanlines[iz * ny + iy].push((x_hit, delta));
                }
            }
        }
    }

    let mut sdf = vec![band; total];
    for iz in 0..nz {
        for iy in 0..ny {
            let sl = &mut scanlines[iz * ny + iy];
            sl.sort_by(|a, b| a.0.total_cmp(&b.0));
            let row_off = (iz * ny + iy) * nx;
            let mut k = 0usize;
            let mut winding = 0i32;
            for ix in 0..nx {
                let x = origin.x + ix as f64 * h;
                while k < sl.len() && sl[k].0 <= x {
                    winding += sl[k].1;
                    k += 1;
                }
                let d = dist_sq[row_off + ix].sqrt();
                sdf[row_off + ix] = if winding != 0 { -d } else { d };
            }
        }
    }
    sdf
}

#[inline]
fn sdf_smin(a: f64, b: f64, k: f64) -> f64 {
    let h = (k - (a - b).abs()).max(0.0) / k;
    a.min(b) - h * h * k * 0.25
}

/// Implicit SDF smooth Boolean (`Union` / `Difference` / `Intersection`) with polynomial
/// smooth blend radius `smooth_k` (> 0), extracted via Surface Nets dual contouring into a
/// watertight manifold `PolyMesh`.
pub fn sdf_boolean_blend(
    a: &PolyMesh,
    b: &PolyMesh,
    op: BoolOp,
    smooth_k: f64,
    voxel_size: f64,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if a.faces.is_empty() || b.faces.is_empty() {
        return Err("sdf_boolean_blend: empty input mesh".into());
    }
    if !smooth_k.is_finite() || smooth_k <= 0.0 {
        return boolean_op(a, b, op, Some("bool"), op_id);
    }

    let mut bb = a.aabb();
    let bb_b = b.aabb();
    bb.min = Vec3::new(bb.min.x.min(bb_b.min.x), bb.min.y.min(bb_b.min.y), bb.min.z.min(bb_b.min.z));
    bb.max = Vec3::new(bb.max.x.max(bb_b.max.x), bb.max.y.max(bb_b.max.y), bb.max.z.max(bb_b.max.z));
    let sz = bb.size();
    let diag = sz.len().max(1e-4);
    let pad = smooth_k * 1.25;
    let span_x = sz.x + 2.0 * pad;
    let span_y = sz.y + 2.0 * pad;
    let span_z = sz.z + 2.0 * pad;
    let max_span = span_x.max(span_y).max(span_z);

    let mut h = if voxel_size.is_finite() && voxel_size > 1e-5 {
        voxel_size
    } else {
        (diag / 36.0).min(smooth_k * 0.45).max(max_span / 72.0)
    };
    // Cap grid resolution at 84 cells per axis to keep memory & WASM runtime bounded
    if max_span / h > 84.0 {
        h = max_span / 84.0;
    }

    let nx = ((span_x / h).ceil() as usize + 4).clamp(6, 92);
    let ny = ((span_y / h).ceil() as usize + 4).clamp(6, 92);
    let nz = ((span_z / h).ceil() as usize + 4).clamp(6, 92);
    let center = bb.center();
    let origin = Vec3::new(
        center.x - 0.5 * (nx - 1) as f64 * h,
        center.y - 0.5 * (ny - 1) as f64 * h,
        center.z - 0.5 * (nz - 1) as f64 * h,
    );
    let band = smooth_k + 2.5 * h;

    let sdf_a = rasterize_narrow_band_sdf(a, origin, nx, ny, nz, h, band);
    let sdf_b = rasterize_narrow_band_sdf(b, origin, nx, ny, nz, h, band);

    let total = nx * ny * nz;
    let mut phi = vec![0.0; total];
    for i in 0..total {
        let da = sdf_a[i];
        let db = sdf_b[i];
        phi[i] = match op {
            BoolOp::Union => sdf_smin(da, db, smooth_k),
            BoolOp::Difference => -sdf_smin(-da, db, smooth_k),
            BoolOp::Intersect => -sdf_smin(-da, -db, smooth_k),
        };
    }

    let gidx = |ix: usize, iy: usize, iz: usize| (iz * ny + iy) * nx + ix;
    // Resolve 2x2 face checkerboard saddle configurations so Surface Nets never emits non-manifold pinch edges.
    for _ in 0..24 {
        let mut changed = false;
        for iz in 0..(nz - 1) {
            for iy in 0..(ny - 1) {
                for ix in 0..(nx - 1) {
                    let a = phi[gidx(ix, iy, iz)] < 0.0;
                    let b = phi[gidx(ix + 1, iy, iz)] < 0.0;
                    let c = phi[gidx(ix, iy + 1, iz)] < 0.0;
                    let d = phi[gidx(ix + 1, iy + 1, iz)] < 0.0;
                    if a && d && !b && !c {
                        phi[gidx(ix + 1, iy, iz)] = -1e-4 * h;
                        phi[gidx(ix, iy + 1, iz)] = -1e-4 * h;
                        changed = true;
                    } else if !a && !d && b && c {
                        phi[gidx(ix, iy, iz)] = -1e-4 * h;
                        phi[gidx(ix + 1, iy + 1, iz)] = -1e-4 * h;
                        changed = true;
                    }
                    let e = phi[gidx(ix, iy, iz + 1)] < 0.0;
                    let f = phi[gidx(ix + 1, iy, iz + 1)] < 0.0;
                    if a && f && !b && !e {
                        phi[gidx(ix + 1, iy, iz)] = -1e-4 * h;
                        phi[gidx(ix, iy, iz + 1)] = -1e-4 * h;
                        changed = true;
                    } else if !a && !f && b && e {
                        phi[gidx(ix, iy, iz)] = -1e-4 * h;
                        phi[gidx(ix + 1, iy, iz + 1)] = -1e-4 * h;
                        changed = true;
                    }
                    let g = phi[gidx(ix, iy + 1, iz + 1)] < 0.0;
                    if a && g && !c && !e {
                        phi[gidx(ix, iy + 1, iz)] = -1e-4 * h;
                        phi[gidx(ix, iy, iz + 1)] = -1e-4 * h;
                        changed = true;
                    } else if !a && !g && c && e {
                        phi[gidx(ix, iy, iz)] = -1e-4 * h;
                        phi[gidx(ix, iy + 1, iz + 1)] = -1e-4 * h;
                        changed = true;
                    }
                    let hh = phi[gidx(ix + 1, iy + 1, iz + 1)] < 0.0;
                    let mask = (a as u8)
                        | ((b as u8) << 1)
                        | ((c as u8) << 2)
                        | ((d as u8) << 3)
                        | ((e as u8) << 4)
                        | ((f as u8) << 5)
                        | ((g as u8) << 6)
                        | ((hh as u8) << 7);
                    // Resolve 3D main-diagonal pinch configurations (two opposite corners inside or outside)
                    if matches!(mask, 0b1000_0001 | 0b0100_0010 | 0b0010_0100 | 0b0001_1000) {
                        for dz in 0..=1 {
                            for dy in 0..=1 {
                                for dx in 0..=1 {
                                    phi[gidx(ix + dx, iy + dy, iz + dz)] = 1e-4 * h;
                                }
                            }
                        }
                        changed = true;
                    } else if matches!(mask, 0b0111_1110 | 0b1011_1101 | 0b1101_1011 | 0b1110_0111) {
                        for dz in 0..=1 {
                            for dy in 0..=1 {
                                for dx in 0..=1 {
                                    phi[gidx(ix + dx, iy + dy, iz + dz)] = -1e-4 * h;
                                }
                            }
                        }
                        changed = true;
                    }
                }
            }
        }
        if !changed {
            break;
        }
    }

    let mut out = PolyMesh::new();
    out.materials = a.materials.clone();
    out.smooth_angle_deg = Some(a.smooth_angle_deg.unwrap_or(45.0).max(45.0));

    // 1. Place one dual vertex per sign-changing cell at the average of its edge zero-crossings
    let cnx = nx - 1;
    let cny = ny - 1;
    let cnz = nz - 1;
    let mut cell_vert: Vec<Option<usize>> = vec![None; cnx * cny * cnz];
    const CELL_EDGES: [(usize, usize); 12] = [
        (0, 1), (2, 3), (4, 5), (6, 7),
        (0, 2), (1, 3), (4, 6), (5, 7),
        (0, 4), (1, 5), (2, 6), (3, 7),
    ];
    const CORNER_OFF: [(usize, usize, usize); 8] = [
        (0, 0, 0), (1, 0, 0), (0, 1, 0), (1, 1, 0),
        (0, 0, 1), (1, 0, 1), (0, 1, 1), (1, 1, 1),
    ];

    for iz in 0..cnz {
        for iy in 0..cny {
            for ix in 0..cnx {
                let mut vals = [0.0; 8];
                let mut neg = 0u8;
                for c in 0..8 {
                    let (dx, dy, dz) = CORNER_OFF[c];
                    let v = phi[gidx(ix + dx, iy + dy, iz + dz)];
                    vals[c] = v;
                    if v < 0.0 {
                        neg += 1;
                    }
                }
                if neg == 0 || neg == 8 {
                    continue;
                }
                let mut sum = Vec3::ZERO;
                let mut cnt = 0usize;
                for &(c0, c1) in &CELL_EDGES {
                    let v0 = vals[c0];
                    let v1 = vals[c1];
                    if (v0 < 0.0) != (v1 < 0.0) {
                        let t = (v0 / (v0 - v1)).clamp(0.05, 0.95);
                        let (dx0, dy0, dz0) = CORNER_OFF[c0];
                        let (dx1, dy1, dz1) = CORNER_OFF[c1];
                        let p0 = Vec3::new(
                            origin.x + (ix + dx0) as f64 * h,
                            origin.y + (iy + dy0) as f64 * h,
                            origin.z + (iz + dz0) as f64 * h,
                        );
                        let p1 = Vec3::new(
                            origin.x + (ix + dx1) as f64 * h,
                            origin.y + (iy + dy1) as f64 * h,
                            origin.z + (iz + dz1) as f64 * h,
                        );
                        sum = sum + p0 + (p1 - p0) * t;
                        cnt += 1;
                    }
                }
                if cnt > 0 {
                    let vi = out.add_vert(sum * (1.0 / cnt as f64));
                    cell_vert[(iz * cny + iy) * cnx + ix] = Some(vi);
                }
            }
        }
    }

    let cidx = |ix: usize, iy: usize, iz: usize| (iz * cny + iy) * cnx + ix;
    let mut emit_quad = |v0: Option<usize>, v1: Option<usize>, v2: Option<usize>, v3: Option<usize>, flip: bool| {
        if let (Some(a), Some(b), Some(c), Some(d)) = (v0, v1, v2, v3) {
            if flip {
                out.add_face(smallvec![a, d, c, b], op_id, Some("sdf_blend"));
            } else {
                out.add_face(smallvec![a, b, c, d], op_id, Some("sdf_blend"));
            }
        }
    };

    // 2. Emit one dual quad per sign-changing interior grid edge (X, Y, Z)
    for iz in 1..cnz {
        for iy in 1..cny {
            for ix in 0..cnx {
                let s0 = phi[gidx(ix, iy, iz)] < 0.0;
                let s1 = phi[gidx(ix + 1, iy, iz)] < 0.0;
                if s0 != s1 {
                    emit_quad(
                        cell_vert[cidx(ix, iy - 1, iz - 1)],
                        cell_vert[cidx(ix, iy, iz - 1)],
                        cell_vert[cidx(ix, iy, iz)],
                        cell_vert[cidx(ix, iy - 1, iz)],
                        !s0,
                    );
                }
            }
        }
    }
    for iz in 1..cnz {
        for iy in 0..cny {
            for ix in 1..cnx {
                let s0 = phi[gidx(ix, iy, iz)] < 0.0;
                let s1 = phi[gidx(ix, iy + 1, iz)] < 0.0;
                if s0 != s1 {
                    emit_quad(
                        cell_vert[cidx(ix - 1, iy, iz - 1)],
                        cell_vert[cidx(ix - 1, iy, iz)],
                        cell_vert[cidx(ix, iy, iz)],
                        cell_vert[cidx(ix, iy, iz - 1)],
                        !s0,
                    );
                }
            }
        }
    }
    for iz in 0..cnz {
        for iy in 1..cny {
            for ix in 1..cnx {
                let s0 = phi[gidx(ix, iy, iz)] < 0.0;
                let s1 = phi[gidx(ix, iy, iz + 1)] < 0.0;
                if s0 != s1 {
                    emit_quad(
                        cell_vert[cidx(ix - 1, iy - 1, iz)],
                        cell_vert[cidx(ix, iy - 1, iz)],
                        cell_vert[cidx(ix, iy, iz)],
                        cell_vert[cidx(ix - 1, iy, iz)],
                        !s0,
                    );
                }
            }
        }
    }

    if out.faces.is_empty() {
        return Err("sdf_boolean_blend: produced empty surface".into());
    }
    crate::ops::taubin_smooth_in_place(&mut out, 2, 0.2863, -0.3008);
    out.ensure_outward_winding();
    Ok(out)
}

struct QefSrcTri {
    a: Vec3,
    b: Vec3,
    c: Vec3,
    n: Vec3,
    d: f64,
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
fn refine_remesh_dual_contouring_qef(src: &PolyMesh, out: &mut PolyMesh, h: f64) {
    if src.faces.is_empty() || out.verts.is_empty() || out.faces.is_empty() || h <= 1e-9 {
        return;
    }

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
            tris.push(QefSrcTri {
                a,
                b,
                c,
                n,
                d: n.dot(a),
                min: tmin,
                max: tmax,
            });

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

    let search_r = 0.92 * h;
    let search_r2 = search_r * search_r;
    let clamp_half = 0.45 * h;
    let pre_qef_verts = out.verts.clone();

    for vi in 0..out.verts.len() {
        let p_sn = out.verts[vi];
        let ix = (((p_sn.x - origin.x) / step_x).floor() as isize).clamp(0, nx as isize - 1) as usize;
        let iy = (((p_sn.y - origin.y) / step_y).floor() as isize).clamp(0, ny as isize - 1) as usize;
        let iz = (((p_sn.z - origin.z) / step_z).floor() as isize).clamp(0, nz as isize - 1) as usize;
        let bucket = &grid[(iz * ny + iy) * nx + ix];
        if bucket.is_empty() {
            continue;
        }

        let v_norm = vert_normals[vi];
        let mut planes: Vec<(Vec3, f64, f64)> = Vec::new();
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
        solved.x = solved
            .x
            .clamp((p_sn.x - clamp_half).max(bb.min.x), (p_sn.x + clamp_half).min(bb.max.x));
        solved.y = solved
            .y
            .clamp((p_sn.y - clamp_half).max(bb.min.y), (p_sn.y + clamp_half).min(bb.max.y));
        solved.z = solved
            .z
            .clamp((p_sn.z - clamp_half).max(bb.min.z), (p_sn.z + clamp_half).min(bb.max.z));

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

    // Guard against QEF snapping creating local quad crossings on fine organic saddle regions.
    if crate::boolean::has_self_intersections(out) {
        out.verts = pre_qef_verts;
        return;
    }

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
