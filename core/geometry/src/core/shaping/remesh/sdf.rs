use crate::boolean::{boolean_op, BoolOp};
use crate::math::Vec3;
use crate::mesh::PolyMesh;
use smallvec::smallvec;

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

            let min_x = a.x.min(b.x).min(c.x) - band;
            let max_x = a.x.max(b.x).max(c.x) + band;
            let min_y = a.y.min(b.y).min(c.y) - band;
            let max_y = a.y.max(b.y).max(c.y) + band;
            let min_z = a.z.min(b.z).min(c.z) - band;
            let max_z = a.z.max(b.z).max(c.z) + band;

            let x0 =
                (((min_x - origin.x) * inv_h).floor() as isize).clamp(0, nx as isize - 1) as usize;
            let x1 =
                (((max_x - origin.x) * inv_h).ceil() as isize).clamp(0, nx as isize - 1) as usize;
            let y0 =
                (((min_y - origin.y) * inv_h).floor() as isize).clamp(0, ny as isize - 1) as usize;
            let y1 =
                (((max_y - origin.y) * inv_h).ceil() as isize).clamp(0, ny as isize - 1) as usize;
            let z0 =
                (((min_z - origin.z) * inv_h).floor() as isize).clamp(0, nz as isize - 1) as usize;
            let z1 =
                (((max_z - origin.z) * inv_h).ceil() as isize).clamp(0, nz as isize - 1) as usize;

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

            let sy_lo = (((a.y.min(b.y).min(c.y) - origin.y) * inv_h).floor() as isize)
                .clamp(0, ny as isize - 1) as usize;
            let sy_hi = (((a.y.max(b.y).max(c.y) - origin.y) * inv_h).ceil() as isize)
                .clamp(0, ny as isize - 1) as usize;
            let sz_lo = (((a.z.min(b.z).min(c.z) - origin.z) * inv_h).floor() as isize)
                .clamp(0, nz as isize - 1) as usize;
            let sz_hi = (((a.z.max(b.z).max(c.z) - origin.z) * inv_h).ceil() as isize)
                .clamp(0, nz as isize - 1) as usize;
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
pub(crate) fn sdf_smin(a: f64, b: f64, k: f64) -> f64 {
    if k <= 1e-12 {
        return a.min(b);
    }
    let h = (k - (a - b).abs()).max(0.0) / k;
    a.min(b) - h * h * k * 0.25
}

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
    bb.min = Vec3::new(
        bb.min.x.min(bb_b.min.x),
        bb.min.y.min(bb_b.min.y),
        bb.min.z.min(bb_b.min.z),
    );
    bb.max = Vec3::new(
        bb.max.x.max(bb_b.max.x),
        bb.max.y.max(bb_b.max.y),
        bb.max.z.max(bb_b.max.z),
    );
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
        (diag / 44.0).min(smooth_k * 0.40).max(max_span / 96.0)
    };
    if max_span / h > 152.0 {
        h = max_span / 152.0;
    }

    let nx = ((span_x / h).ceil() as usize + 4).clamp(6, 160);
    let ny = ((span_y / h).ceil() as usize + 4).clamp(6, 160);
    let nz = ((span_z / h).ceil() as usize + 4).clamp(6, 160);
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

    let mut out = extract_sdf_surface_nets(&mut phi, origin, nx, ny, nz, h, "sdf_blend", 2, op_id)?;
    out.materials = a.materials.clone();
    out.smooth_angle_deg = Some(a.smooth_angle_deg.unwrap_or(45.0).max(45.0));
    Ok(out)
}

pub fn sdf_smooth_union_many(
    meshes: &[&PolyMesh],
    smooth_k: f64,
    voxel_size: f64,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if meshes.is_empty() {
        return Err("sdf_smooth_union_many: empty input list".into());
    }
    if meshes.len() == 1 {
        return Ok(meshes[0].clone());
    }
    if meshes.iter().any(|m| m.faces.is_empty()) {
        return Err("sdf_smooth_union_many: empty input mesh".into());
    }
    let k = if smooth_k.is_finite() && smooth_k > 0.0 {
        smooth_k
    } else {
        1e-5
    };
    let mut bb = meshes[0].aabb();
    for m in &meshes[1..] {
        let mb = m.aabb();
        bb.min = Vec3::new(bb.min.x.min(mb.min.x), bb.min.y.min(mb.min.y), bb.min.z.min(mb.min.z));
        bb.max = Vec3::new(bb.max.x.max(mb.max.x), bb.max.y.max(mb.max.y), bb.max.z.max(mb.max.z));
    }
    let sz = bb.size();
    let diag = sz.len().max(1e-4);
    let pad = k * 1.25;
    let span_x = sz.x + 2.0 * pad;
    let span_y = sz.y + 2.0 * pad;
    let span_z = sz.z + 2.0 * pad;
    let max_span = span_x.max(span_y).max(span_z);

    let mut h = if voxel_size.is_finite() && voxel_size > 1e-5 {
        voxel_size
    } else {
        (diag / 44.0).min(k * 0.40).max(max_span / 96.0)
    };
    if max_span / h > 152.0 {
        h = max_span / 152.0;
    }

    let nx = ((span_x / h).ceil() as usize + 4).clamp(6, 160);
    let ny = ((span_y / h).ceil() as usize + 4).clamp(6, 160);
    let nz = ((span_z / h).ceil() as usize + 4).clamp(6, 160);
    let center = bb.center();
    let origin = Vec3::new(
        center.x - 0.5 * (nx - 1) as f64 * h,
        center.y - 0.5 * (ny - 1) as f64 * h,
        center.z - 0.5 * (nz - 1) as f64 * h,
    );
    let band = k + 2.5 * h;

    let mut phi = rasterize_narrow_band_sdf(meshes[0], origin, nx, ny, nz, h, band);
    for m in &meshes[1..] {
        let dm = rasterize_narrow_band_sdf(m, origin, nx, ny, nz, h, band);
        for i in 0..phi.len() {
            phi[i] = sdf_smin(phi[i], dm[i], k);
        }
    }

    let mut out = extract_sdf_surface_nets(&mut phi, origin, nx, ny, nz, h, "sdf_union_all", 2, op_id)?;
    out.materials = meshes[0].materials.clone();
    out.smooth_angle_deg = Some(meshes[0].smooth_angle_deg.unwrap_or(80.0).max(60.0));
    Ok(out)
}

#[expect(clippy::too_many_arguments, reason = "SDF grid dimensions and extraction options")]
pub(crate) fn extract_sdf_surface_nets(
    phi: &mut [f64],
    origin: Vec3,
    nx: usize,
    ny: usize,
    nz: usize,
    h: f64,
    face_tag: &str,
    smooth_iters: usize,
    op_id: u32,
) -> Result<PolyMesh, String> {
    let gidx = |ix: usize, iy: usize, iz: usize| (iz * ny + iy) * nx + ix;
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
                    if matches!(mask, 0b1000_0001 | 0b0100_0010 | 0b0010_0100 | 0b0001_1000) {
                        for dz in 0..=1 {
                            for dy in 0..=1 {
                                for dx in 0..=1 {
                                    phi[gidx(ix + dx, iy + dy, iz + dz)] = 1e-4 * h;
                                }
                            }
                        }
                        changed = true;
                    } else if matches!(mask, 0b0111_1110 | 0b1011_1101 | 0b1101_1011 | 0b1110_0111)
                    {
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
    out.smooth_angle_deg = Some(60.0);

    let cnx = nx - 1;
    let cny = ny - 1;
    let cnz = nz - 1;
    let mut cell_vert: Vec<Option<usize>> = vec![None; cnx * cny * cnz];
    const CELL_EDGES: [(usize, usize); 12] = [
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
    const CORNER_OFF: [(usize, usize, usize); 8] = [
        (0, 0, 0),
        (1, 0, 0),
        (0, 1, 0),
        (1, 1, 0),
        (0, 0, 1),
        (1, 0, 1),
        (0, 1, 1),
        (1, 1, 1),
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
    let mut emit_quad =
        |v0: Option<usize>, v1: Option<usize>, v2: Option<usize>, v3: Option<usize>, flip: bool| {
            if let (Some(a), Some(b), Some(c), Some(d)) = (v0, v1, v2, v3) {
                if flip {
                    out.add_face(smallvec![a, d, c, b], op_id, Some(face_tag));
                } else {
                    out.add_face(smallvec![a, b, c, d], op_id, Some(face_tag));
                }
            }
        };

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
        return Err(format!("{face_tag}: produced empty surface"));
    }
    project_verts_to_isosurface(&mut out, phi, origin, nx, ny, nz, h, 2, 0.45 * h);
    if smooth_iters > 0 {
        crate::ops::taubin_smooth_in_place(&mut out, smooth_iters, 0.2863, -0.3008);
    }
    out.ensure_outward_winding();
    Ok(out)
}

#[inline]
fn sample_trilinear(
    phi: &[f64],
    origin: Vec3,
    nx: usize,
    ny: usize,
    nz: usize,
    h: f64,
    p: Vec3,
) -> Option<f64> {
    let inv_h = 1.0 / h;
    let fx = (p.x - origin.x) * inv_h;
    let fy = (p.y - origin.y) * inv_h;
    let fz = (p.z - origin.z) * inv_h;
    if fx < 0.0
        || fy < 0.0
        || fz < 0.0
        || fx >= (nx - 1) as f64
        || fy >= (ny - 1) as f64
        || fz >= (nz - 1) as f64
    {
        return None;
    }
    let ix = fx.floor() as usize;
    let iy = fy.floor() as usize;
    let iz = fz.floor() as usize;
    let tx = fx - ix as f64;
    let ty = fy - iy as f64;
    let tz = fz - iz as f64;
    let gidx = |x: usize, y: usize, z: usize| (z * ny + y) * nx + x;
    let c000 = phi[gidx(ix, iy, iz)];
    let c100 = phi[gidx(ix + 1, iy, iz)];
    let c010 = phi[gidx(ix, iy + 1, iz)];
    let c110 = phi[gidx(ix + 1, iy + 1, iz)];
    let c001 = phi[gidx(ix, iy, iz + 1)];
    let c101 = phi[gidx(ix + 1, iy, iz + 1)];
    let c011 = phi[gidx(ix, iy + 1, iz + 1)];
    let c111 = phi[gidx(ix + 1, iy + 1, iz + 1)];
    let c00 = c000 + (c100 - c000) * tx;
    let c10 = c010 + (c110 - c010) * tx;
    let c01 = c001 + (c101 - c001) * tx;
    let c11 = c011 + (c111 - c011) * tx;
    let c0 = c00 + (c10 - c00) * ty;
    let c1 = c01 + (c11 - c01) * ty;
    Some(c0 + (c1 - c0) * tz)
}

#[expect(clippy::too_many_arguments, reason = "isosurface projection grid and step parameters")]
fn project_verts_to_isosurface(
    mesh: &mut PolyMesh,
    phi: &[f64],
    origin: Vec3,
    nx: usize,
    ny: usize,
    nz: usize,
    h: f64,
    iters: usize,
    max_step: f64,
) {
    let eps = 0.35 * h;
    let inv_2eps = 1.0 / (2.0 * eps);
    let max_f = 1.5 * h;
    for _ in 0..iters {
        for v in &mut mesh.verts {
            let p = *v;
            let Some(f) = sample_trilinear(phi, origin, nx, ny, nz, h, p) else {
                continue;
            };
            if !f.is_finite() || f.abs() > max_f {
                continue;
            }
            let (Some(fxp), Some(fxn), Some(fyp), Some(fyn), Some(fzp), Some(fzn)) = (
                sample_trilinear(phi, origin, nx, ny, nz, h, Vec3::new(p.x + eps, p.y, p.z)),
                sample_trilinear(phi, origin, nx, ny, nz, h, Vec3::new(p.x - eps, p.y, p.z)),
                sample_trilinear(phi, origin, nx, ny, nz, h, Vec3::new(p.x, p.y + eps, p.z)),
                sample_trilinear(phi, origin, nx, ny, nz, h, Vec3::new(p.x, p.y - eps, p.z)),
                sample_trilinear(phi, origin, nx, ny, nz, h, Vec3::new(p.x, p.y, p.z + eps)),
                sample_trilinear(phi, origin, nx, ny, nz, h, Vec3::new(p.x, p.y, p.z - eps)),
            ) else {
                continue;
            };
            let grad = Vec3::new((fxp - fxn) * inv_2eps, (fyp - fyn) * inv_2eps, (fzp - fzn) * inv_2eps);
            let g2 = grad.dot(grad);
            if !g2.is_finite() || g2 < 1e-12 {
                continue;
            }
            let mut step = grad * (-f / g2);
            let slen = step.len();
            if slen > max_step {
                step = step * (max_step / slen);
            }
            let cand = p + step;
            if cand.is_finite() {
                *v = cand;
            }
        }
    }
}
