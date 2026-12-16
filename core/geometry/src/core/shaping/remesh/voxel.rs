//! Surface Nets voxel remesher (scanline-parity voxelizer + dual contouring + smoothing).
//!
//! GEO-04: this PolyMesh-native remesher is canonical for BOTH paths by
//! owner decision — the modeling path (Scene ops + `forma_bridge.rs`)
//! calls it directly, and the print-prep path delegates to it through
//! the `conditioning::voxel::voxel_remesh` adapter (which pre-seals
//! broken soups, prunes internal shells, and transfers material/part
//! labels). Conditioning's former vendored SDF/Freudenthal remesher was
//! retired in favor of this single implementation. See
//! `DOKUMENTASI-GAP-PARITAS-BLENDER.md` Kategori 1.4.
use crate::math::Vec3;
use crate::mesh::PolyMesh;
use smallvec::smallvec;

use super::dual::refine_remesh_dual_contouring_qef;

/// Transfer per-face material and per-corner UV/color from source mesh to target mesh
/// via nearest-face projection (audit E6 voxel remesh attribute preservation).
fn transfer_attributes_nearest(src: &PolyMesh, dst: &mut PolyMesh) {
    if dst.faces.is_empty() {
        return;
    }
    // Build src face centers for nearest lookup.
    let src_centers: Vec<Vec3> = (0..src.faces.len()).map(|fi| src.face_centroid(fi)).collect();
    
    for dst_fi in 0..dst.faces.len() {
        let dst_center = dst.face_centroid(dst_fi);
        // Find nearest src face by center distance.
        let mut best_src_fi = 0;
        let mut best_dist_sq = (src_centers[0] - dst_center).len_sq();
        for (src_fi, &sc) in src_centers.iter().enumerate().skip(1) {
            let d = (sc - dst_center).len_sq();
            if d < best_dist_sq {
                best_dist_sq = d;
                best_src_fi = src_fi;
            }
        }
        
        // Transfer material.
        dst.faces[dst_fi].mat_id = src.faces[best_src_fi].mat_id;
        
        // Project dst face corner UVs from src face barycentric (if src has UVs).
        if !src.faces[best_src_fi].uvs.is_empty() && src.faces[best_src_fi].uvs.len() == src.faces[best_src_fi].verts.len() {
            let src_face = &src.faces[best_src_fi];
            let tri_count = src_face.verts.len().saturating_sub(2);
            if tri_count > 0 {
                // Fan triangulation from first vertex.
                let v0 = src.verts[src_face.verts[0]];
                let uv0 = src_face.uvs[0];
                let dst_verts_copy: Vec<usize> = dst.faces[dst_fi].verts.iter().copied().collect();
                dst.faces[dst_fi].uvs.clear();
                for &dst_vi in &dst_verts_copy {
                    let p = dst.verts[dst_vi];
                    // Find barycentric coords in src face fan triangulation.
                    let mut found_uv = None;
                    for i in 0..tri_count {
                        let v1 = src.verts[src_face.verts[i + 1]];
                        let v2 = src.verts[src_face.verts[i + 2]];
                        let uv1 = src_face.uvs[i + 1];
                        let uv2 = src_face.uvs[i + 2];
                        
                        // Barycentric coords of p in triangle (v0, v1, v2).
                        let e1 = v1 - v0;
                        let e2 = v2 - v0;
                        let ep = p - v0;
                        let d00 = e1.dot(e1);
                        let d01 = e1.dot(e2);
                        let d11 = e2.dot(e2);
                        let d20 = ep.dot(e1);
                        let d21 = ep.dot(e2);
                        let denom = d00 * d11 - d01 * d01;
                        if denom.abs() > 1e-12 {
                            let w1 = (d11 * d20 - d01 * d21) / denom;
                            let w2 = (d00 * d21 - d01 * d20) / denom;
                            let w0 = 1.0 - w1 - w2;
                            // Accept if inside triangle (w0, w1, w2 all >= -eps).
                            if w0 >= -0.01 && w1 >= -0.01 && w2 >= -0.01 {
                                let u = w0 * uv0[0] as f64 + w1 * uv1[0] as f64 + w2 * uv2[0] as f64;
                                let v = w0 * uv0[1] as f64 + w1 * uv1[1] as f64 + w2 * uv2[1] as f64;
                                found_uv = Some([u as f32, v as f32]);
                                break;
                            }
                        }
                    }
                    dst.faces[dst_fi].uvs.push(found_uv.unwrap_or([0.0, 0.0]));
                }
            }
        }
        
        // Transfer colors (if src has colors).
        if !src.faces[best_src_fi].colors.is_empty() && src.faces[best_src_fi].colors.len() == src.faces[best_src_fi].verts.len() {
            let src_face = &src.faces[best_src_fi];
            let tri_count = src_face.verts.len().saturating_sub(2);
            if tri_count > 0 {
                let v0 = src.verts[src_face.verts[0]];
                let col0 = src_face.colors[0];
                let dst_verts_copy: Vec<usize> = dst.faces[dst_fi].verts.iter().copied().collect();
                dst.faces[dst_fi].colors.clear();
                for &dst_vi in &dst_verts_copy {
                    let p = dst.verts[dst_vi];
                    let mut found_col = None;
                    for i in 0..tri_count {
                        let v1 = src.verts[src_face.verts[i + 1]];
                        let v2 = src.verts[src_face.verts[i + 2]];
                        let col1 = src_face.colors[i + 1];
                        let col2 = src_face.colors[i + 2];
                        
                        let e1 = v1 - v0;
                        let e2 = v2 - v0;
                        let ep = p - v0;
                        let d00 = e1.dot(e1);
                        let d01 = e1.dot(e2);
                        let d11 = e2.dot(e2);
                        let d20 = ep.dot(e1);
                        let d21 = ep.dot(e2);
                        let denom = d00 * d11 - d01 * d01;
                        if denom.abs() > 1e-12 {
                            let w1 = (d11 * d20 - d01 * d21) / denom;
                            let w2 = (d00 * d21 - d01 * d20) / denom;
                            let w0 = 1.0 - w1 - w2;
                            if w0 >= -0.01 && w1 >= -0.01 && w2 >= -0.01 {
                                let r = (w0 * col0[0] as f64 + w1 * col1[0] as f64 + w2 * col2[0] as f64).clamp(0.0, 1.0);
                                let g = (w0 * col0[1] as f64 + w1 * col1[1] as f64 + w2 * col2[1] as f64).clamp(0.0, 1.0);
                                let b = (w0 * col0[2] as f64 + w1 * col1[2] as f64 + w2 * col2[2] as f64).clamp(0.0, 1.0);
                                let a = (w0 * col0[3] as f64 + w1 * col1[3] as f64 + w2 * col2[3] as f64).clamp(0.0, 1.0);
                                found_col = Some([r as f32, g as f32, b as f32, a as f32]);
                                break;
                            }
                        }
                    }
                    dst.faces[dst_fi].colors.push(found_col.unwrap_or([1.0, 1.0, 1.0, 1.0]));
                }
            }
        }
    }
}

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
    let mut h = if voxel_size.is_finite() && voxel_size > 1e-5 {
        voxel_size
    } else {
        diag / 28.0
    };
    let max_axis = sz.x.max(sz.y).max(sz.z);
    if max_axis / h > 512.0 {
        h = max_axis / 512.0;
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
        r0: f64,
        p0: f64,
        q0: f64,
        r1: f64,
        p1: f64,
        q1: f64,
        r2: f64,
        p2: f64,
        q2: f64,
        op: f64,
        oq: f64,
        np: usize,
        nq: usize,
        eps_p: f64,
        eps_q: f64,
        h: f64,
        inv_h: f64,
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
                v0.x,
                v0.y,
                v0.z,
                v1.x,
                v1.y,
                v1.z,
                v2.x,
                v2.y,
                v2.z,
                origin.y,
                origin.z,
                ny,
                nz,
                eps_y,
                eps_z,
                h,
                inv_h,
                |iy, iz, x_hit, delta| scanlines[iz * ny + iy].push((x_hit, delta)),
            );
            project_tri_scanlines(
                v0.y,
                v0.x,
                v0.z,
                v1.y,
                v1.x,
                v1.z,
                v2.y,
                v2.x,
                v2.z,
                origin.x,
                origin.z,
                nx,
                nz,
                eps_x,
                eps_z,
                h,
                inv_h,
                |ix, iz, y_hit, _| scan_y[iz * nx + ix].push(y_hit),
            );
            project_tri_scanlines(
                v0.z,
                v0.x,
                v0.y,
                v1.z,
                v1.x,
                v1.y,
                v2.z,
                v2.x,
                v2.y,
                origin.x,
                origin.y,
                nx,
                ny,
                eps_x,
                eps_y,
                h,
                inv_h,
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
                    let ix0 = (((x_in - origin.x) * inv_h).ceil() as isize)
                        .clamp(1, nx as isize - 2) as usize;
                    let ix1 = (((x_out - origin.x) * inv_h).floor() as isize)
                        .clamp(1, nx as isize - 2) as usize;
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
                    if inside[idx3(x, y, z)] {
                        mask |= 1;
                    }
                    if inside[idx3(x + 1, y, z)] {
                        mask |= 2;
                    }
                    if inside[idx3(x, y + 1, z)] {
                        mask |= 4;
                    }
                    if inside[idx3(x + 1, y + 1, z)] {
                        mask |= 8;
                    }
                    if inside[idx3(x, y, z + 1)] {
                        mask |= 16;
                    }
                    if inside[idx3(x + 1, y, z + 1)] {
                        mask |= 32;
                    }
                    if inside[idx3(x, y + 1, z + 1)] {
                        mask |= 64;
                    }
                    if inside[idx3(x + 1, y + 1, z + 1)] {
                        mask |= 128;
                    }
                    if MANIFOLD_MASK[mask as usize] {
                        continue;
                    }
                    let x0_in = x >= 1 && x <= nx - 2;
                    let x1_in = x < nx - 2;
                    let mut interior = 0u8;
                    if x0_in && y0_in && z0_in {
                        interior |= 1;
                    }
                    if x1_in && y0_in && z0_in {
                        interior |= 2;
                    }
                    if x0_in && y1_in && z0_in {
                        interior |= 4;
                    }
                    if x1_in && y1_in && z0_in {
                        interior |= 8;
                    }
                    if x0_in && y0_in && z1_in {
                        interior |= 16;
                    }
                    if x1_in && y0_in && z1_in {
                        interior |= 32;
                    }
                    if x0_in && y1_in && z1_in {
                        interior |= 64;
                    }
                    if x1_in && y1_in && z1_in {
                        interior |= 128;
                    }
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
                        if best_add & 1 != 0 {
                            inside[idx3(x, y, z)] = true;
                        }
                        if best_add & 2 != 0 {
                            inside[idx3(x + 1, y, z)] = true;
                        }
                        if best_add & 4 != 0 {
                            inside[idx3(x, y + 1, z)] = true;
                        }
                        if best_add & 8 != 0 {
                            inside[idx3(x + 1, y + 1, z)] = true;
                        }
                        if best_add & 16 != 0 {
                            inside[idx3(x, y, z + 1)] = true;
                        }
                        if best_add & 32 != 0 {
                            inside[idx3(x + 1, y, z + 1)] = true;
                        }
                        if best_add & 64 != 0 {
                            inside[idx3(x, y + 1, z + 1)] = true;
                        }
                        if best_add & 128 != 0 {
                            inside[idx3(x + 1, y + 1, z + 1)] = true;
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
    out.materials = mesh.materials.clone();
    out.smooth_angle_deg = mesh.smooth_angle_deg;
    out.weighted_normals = mesh.weighted_normals;

    // Flat O(1) cell-to-vertex table (zero HashMap allocations!)
    let mut cell_vert = vec![u32::MAX; nx * ny * nz];
    const CUBE_EDGES: [(usize, usize); 12] = [
        (0, 1),
        (2, 3),
        (4, 5),
        (6, 7),
        (0, 2),
        (1, 3),
        (4, 6),
        (5, 7),
        (0, 4),
        (1, 5),
        (2, 6),
        (3, 7),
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
                if c0 {
                    mask |= 1;
                }
                if c1 {
                    mask |= 2;
                }
                if c2 {
                    mask |= 4;
                }
                if c3 {
                    mask |= 8;
                }
                if c4 {
                    mask |= 16;
                }
                if c5 {
                    mask |= 32;
                }
                if c6 {
                    mask |= 64;
                }
                if c7 {
                    mask |= 128;
                }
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
                                mid.y =
                                    snap(&scan_y[(z + dz) * nx + (x + dx)], py0, py0 + h, mid.y);
                            }
                            4 => {
                                let dx = a & 1;
                                let dy = (a >> 1) & 1;
                                mid.z =
                                    snap(&scan_z[(y + dy) * nx + (x + dx)], pz0, pz0 + h, mid.z);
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
            if !nbrs[a].contains(&b) {
                nbrs[a].push(b);
            }
            if !nbrs[b].contains(&a) {
                nbrs[b].push(a);
            }
        }
    }
    let mut prev = vec![Vec3::ZERO; nv];
    for _ in 0..taubin_passes {
        for &factor in &[taubin_lambda, taubin_mu] {
            prev.copy_from_slice(&out.verts);
            for vi in 0..nv {
                let nb = &nbrs[vi];
                if nb.is_empty() {
                    continue;
                }
                let mut avg = Vec3::ZERO;
                for &ni in nb {
                    avg += prev[ni];
                }
                avg = avg / (nb.len() as f64);
                out.verts[vi] = prev[vi] + (avg - prev[vi]) * factor;
            }
        }
    }

    out.ensure_outward_winding();
    let comps = crate::boolean::connected_face_groups(&out);
    if comps.len() > 1
        && crate::boolean::check_overlapping_components(&out) != crate::boolean::OverlapCheck::Clear
    {
        let max_faces = comps.iter().map(|c| c.len()).max().unwrap_or(0);
        let mut keep_face = vec![true; out.faces.len()];
        let mut dropped_any = false;
        for c in &comps {
            // Drop tiny 1-voxel scanline/checkerboard artifacts (e.g. 6-face cubes)
            // that overlap the main remeshed shell.
            if c.len() <= 12 && c.len().saturating_mul(100) <= max_faces {
                for &fi in c {
                    keep_face[fi] = false;
                }
                dropped_any = true;
            }
        }
        if dropped_any {
            let mut filtered = PolyMesh::new();
            filtered.materials = out.materials.clone();
            filtered.surfaces = out.surfaces.clone();
            filtered.uv_layers = out.uv_layers.clone();
            filtered.smooth_angle_deg = out.smooth_angle_deg;
            filtered.weighted_normals = out.weighted_normals;
            let mut vmap = vec![usize::MAX; out.verts.len()];
            for (fi, f) in out.faces.iter().enumerate() {
                if !keep_face[fi] {
                    continue;
                }
                let mut nf = f.clone();
                for vi in &mut nf.verts {
                    let old = *vi;
                    if vmap[old] == usize::MAX {
                        vmap[old] = filtered.verts.len();
                        filtered.verts.push(out.verts[old]);
                    }
                    *vi = vmap[old];
                }
                filtered.faces.push(nf);
            }
            out = filtered;
        }
    }
    
    // Audit E6: transfer material per-face + UV/color via nearest-face barycentric projection.
    transfer_attributes_nearest(&mesh, &mut out);
    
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
    if max_axis / h > 512.0 {
        h = max_axis / 512.0;
    }
    refine_remesh_dual_contouring_qef(mesh, &mut out, h);
    if smooth_iters > 0 {
        crate::ops::taubin_smooth_in_place(&mut out, smooth_iters.min(24), 0.5, -0.53);
        out.ensure_outward_winding();
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remesh_voxel_preserves_material_uv_color() {
        // Audit E6: voxel remesh must transfer material + UV + color via
        // nearest-face barycentric projection instead of discarding them.
        let mut m = crate::primitives::make_box(2.0, 2.0, 2.0, 1);
        for (fi, f) in m.faces.iter_mut().enumerate() {
            f.mat_id = if fi < 3 { 0 } else { 1 };
            f.uvs = vec![[0.1, 0.2], [0.3, 0.4], [0.5, 0.6], [0.7, 0.8]];
            f.colors = vec![[1.0, 0.0, 0.0, 1.0], [0.0, 1.0, 0.0, 1.0], [0.0, 0.0, 1.0, 1.0], [1.0, 1.0, 0.0, 1.0]];
        }
        let out = remesh_voxel(&m, 0.5, 2).unwrap();
        // Material transfer: result faces carry nearest source material.
        assert!(out.faces.iter().any(|f| f.mat_id == 0));
        assert!(out.faces.iter().any(|f| f.mat_id == 1));
        // UV transfer: every result face corner has UV.
        assert!(
            out.faces.iter().all(|f| f.uvs.len() == f.verts.len()),
            "E6: voxel remesh must preserve UV per corner"
        );
        assert!(
            out.faces.iter().flat_map(|f| &f.uvs).all(|uv| uv[0].is_finite() && uv[1].is_finite()),
            "E6: transferred UVs must be finite"
        );
        // Color transfer: every result face corner has color.
        assert!(
            out.faces.iter().all(|f| f.colors.len() == f.verts.len()),
            "E6: voxel remesh must preserve color per corner"
        );
        assert!(
            out.faces.iter().flat_map(|f| &f.colors).all(|c| c.iter().all(|&v| v.is_finite())),
            "E6: transferred colors must be finite"
        );
    }
}
