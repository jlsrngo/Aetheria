
use crate::math::Vec3;
use crate::mesh::PolyMesh;
use std::f64::consts::PI;

pub fn make_capsule(
    rx: f64,
    ry: f64,
    total_length: f64,
    segs: usize,
    hemi_rings: usize,
    centered: bool,
    op_id: u32,
) -> PolyMesh {
    let rx = rx.abs().max(1e-4);
    let ry = ry.abs().max(1e-4);
    let cap_h = rx.max(ry);
    let len = total_length.abs().max(cap_h * 2.0 + 1e-4);
    let segs = segs.clamp(6, 128);
    let hemi = hemi_rings.clamp(2, 32);

    let cyl_half = (0.5 * len - cap_h).max(0.0);
    let z_shift = if centered { 0.0 } else { 0.5 * len };
    let z_min = -0.5 * len + z_shift;
    let inv_len = 1.0 / len.max(1e-9);

    let mut rings: Vec<(f64, f64, f64)> = Vec::with_capacity(hemi * 2 + 2);
    for r in 1..=hemi {
        let phi = -0.5 * PI + (r as f64 / hemi as f64) * (0.5 * PI);
        let c = phi.cos();
        let s = phi.sin();
        rings.push((rx * c, ry * c, -cyl_half + cap_h * s + z_shift));
    }
    for r in 0..hemi {
        let phi = (r as f64 / hemi as f64) * (0.5 * PI);
        let c = phi.cos();
        let s = phi.sin();
        rings.push((rx * c, ry * c, cyl_half + cap_h * s + z_shift));
    }

    let mut m = PolyMesh::new();
    let bot_pole = m.add_vert(Vec3::new(0.0, 0.0, -cyl_half - cap_h + z_shift));
    let mut ring_starts = Vec::with_capacity(rings.len());
    for &(rrx, rry, rz) in &rings {
        let start = m.verts.len();
        ring_starts.push(start);
        for s in 0..segs {
            let th = (s as f64 / segs as f64) * 2.0 * PI;
            m.add_vert(Vec3::new(rrx * th.cos(), rry * th.sin(), rz));
        }
    }
    let top_pole = m.add_vert(Vec3::new(0.0, 0.0, cyl_half + cap_h + z_shift));

    let v_first = ((rings[0].2 - z_min) * inv_len) as f32;
    let first_ring = ring_starts[0];
    for s in 0..segs {
        let sn = (s + 1) % segs;
        let u0 = s as f32 / segs as f32;
        let u1 = (s + 1) as f32 / segs as f32;
        let fi = m.add_face([bot_pole, first_ring + sn, first_ring + s].as_slice(), op_id, None);
        m.faces[fi].uvs = vec![[0.5 * (u0 + u1), 0.0], [u1, v_first], [u0, v_first]];
    }

    for ri in 0..(rings.len() - 1) {
        let r0 = ring_starts[ri];
        let r1 = ring_starts[ri + 1];
        let v0 = ((rings[ri].2 - z_min) * inv_len) as f32;
        let v1 = ((rings[ri + 1].2 - z_min) * inv_len) as f32;
        for s in 0..segs {
            let sn = (s + 1) % segs;
            let u0 = s as f32 / segs as f32;
            let u1 = (s + 1) as f32 / segs as f32;
            let fi = m.add_face([r0 + s, r0 + sn, r1 + sn, r1 + s].as_slice(), op_id, None);
            m.faces[fi].uvs = vec![[u0, v0], [u1, v0], [u1, v1], [u0, v1]];
        }
    }

    let last_ri = rings.len() - 1;
    let last_ring = ring_starts[last_ri];
    let v_last = ((rings[last_ri].2 - z_min) * inv_len) as f32;
    for s in 0..segs {
        let sn = (s + 1) % segs;
        let u0 = s as f32 / segs as f32;
        let u1 = (s + 1) as f32 / segs as f32;
        let fi = m.add_face([last_ring + s, last_ring + sn, top_pole].as_slice(), op_id, None);
        m.faces[fi].uvs = vec![[u0, v_last], [u1, v_last], [0.5 * (u0 + u1), 1.0]];
    }

    m.ensure_outward_winding();
    m
}

pub fn make_tapered_capsule(
    r_bottom: f64,
    r_top: f64,
    length: f64,
    segs: usize,
    hemi_rings: usize,
    op_id: u32,
) -> PolyMesh {
    let r_bot = r_bottom.abs().max(1e-4);
    let r_top = r_top.abs().max(1e-4);
    let len = length.abs().max(1e-4);
    let segs = segs.clamp(6, 128);
    let hemi = hemi_rings.clamp(2, 16);

    let bot_cap_h = (r_bot * 0.40).min(len * 0.25);
    let top_cap_h = (r_top * 0.40).min(len * 0.25);
    let z_bot_shoulder = bot_cap_h;
    let z_top_shoulder = (len - top_cap_h).max(z_bot_shoulder + 1e-4);
    let inv_len = 1.0 / len;

    let mut rings: Vec<(f64, f64)> = Vec::with_capacity(hemi * 2 + 2);
    for r in 1..=hemi {
        let phi = -0.5 * PI + (r as f64 / hemi as f64) * (0.5 * PI);
        rings.push((r_bot * phi.cos(), z_bot_shoulder + bot_cap_h * phi.sin()));
    }
    for r in 0..hemi {
        let phi = (r as f64 / hemi as f64) * (0.5 * PI);
        rings.push((r_top * phi.cos(), z_top_shoulder + top_cap_h * phi.sin()));
    }

    let mut m = PolyMesh::new();
    let bot_pole = m.add_vert(Vec3::new(0.0, 0.0, 0.0));
    let mut ring_starts = Vec::with_capacity(rings.len());
    for &(rad, rz) in &rings {
        let start = m.verts.len();
        ring_starts.push(start);
        for s in 0..segs {
            let th = (s as f64 / segs as f64) * 2.0 * PI;
            m.add_vert(Vec3::new(rad * th.cos(), rad * th.sin(), rz));
        }
    }
    let top_pole = m.add_vert(Vec3::new(0.0, 0.0, len));

    let v_first = (rings[0].1 * inv_len) as f32;
    let first_ring = ring_starts[0];
    for s in 0..segs {
        let sn = (s + 1) % segs;
        let u0 = s as f32 / segs as f32;
        let u1 = (s + 1) as f32 / segs as f32;
        let fi = m.add_face([bot_pole, first_ring + sn, first_ring + s].as_slice(), op_id, None);
        m.faces[fi].uvs = vec![[0.5 * (u0 + u1), 0.0], [u1, v_first], [u0, v_first]];
    }

    for ri in 0..(rings.len() - 1) {
        let r0 = ring_starts[ri];
        let r1 = ring_starts[ri + 1];
        let v0 = (rings[ri].1 * inv_len) as f32;
        let v1 = (rings[ri + 1].1 * inv_len) as f32;
        for s in 0..segs {
            let sn = (s + 1) % segs;
            let u0 = s as f32 / segs as f32;
            let u1 = (s + 1) as f32 / segs as f32;
            let fi = m.add_face([r0 + s, r0 + sn, r1 + sn, r1 + s].as_slice(), op_id, None);
            m.faces[fi].uvs = vec![[u0, v0], [u1, v0], [u1, v1], [u0, v1]];
        }
    }

    let last_ri = rings.len() - 1;
    let last_ring = ring_starts[last_ri];
    let v_last = (rings[last_ri].1 * inv_len) as f32;
    for s in 0..segs {
        let sn = (s + 1) % segs;
        let u0 = s as f32 / segs as f32;
        let u1 = (s + 1) as f32 / segs as f32;
        let fi = m.add_face([last_ring + s, last_ring + sn, top_pole].as_slice(), op_id, None);
        m.faces[fi].uvs = vec![[u0, v_last], [u1, v_last], [0.5 * (u0 + u1), 1.0]];
    }

    m.ensure_outward_winding();
    m
}

pub fn make_open_sheet(
    grid: &[Vec<Vec3>],
    wrap_u: bool,
    op_id: u32,
) -> Result<PolyMesh, String> {
    let rows = grid.len();
    if rows < 2 {
        return Err("open_sheet requires at least 2 rows".into());
    }
    let cols = grid[0].len();
    let min_cols = if wrap_u { 3 } else { 2 };
    if cols < min_cols {
        return Err(format!("open_sheet requires at least {min_cols} columns (got {cols})"));
    }
    if rows * cols > 65_536 {
        return Err(format!("open_sheet grid too large ({rows}x{cols} > 65536)"));
    }
    for (r, row) in grid.iter().enumerate() {
        if row.len() != cols {
            return Err(format!("open_sheet row {r} has {} cols, expected {cols}", row.len()));
        }
        for p in row {
            if !p.x.is_finite() || !p.y.is_finite() || !p.z.is_finite() {
                return Err("open_sheet contains non-finite vertex coordinates".into());
            }
        }
    }

    let mut m = PolyMesh::new();
    for row in grid {
        for &p in row {
            m.add_vert(p);
        }
    }

    let n_u = if wrap_u { cols } else { cols - 1 };
    let u_denom = n_u.max(1) as f32;
    let v_denom = (rows - 1).max(1) as f32;

    for r in 0..(rows - 1) {
        let v0 = r as f32 / v_denom;
        let v1 = (r + 1) as f32 / v_denom;
        for c in 0..n_u {
            let cn = (c + 1) % cols;
            let u0 = c as f32 / u_denom;
            let u1 = (c + 1) as f32 / u_denom;
            let a = r * cols + c;
            let b = r * cols + cn;
            let d = (r + 1) * cols + c;
            let e = (r + 1) * cols + cn;
            let fi = m.add_face([a, b, e, d].as_slice(), op_id, None);
            m.faces[fi].uvs = vec![[u0, v0], [u1, v0], [u1, v1], [u0, v1]];
        }
    }

    Ok(m)
}

pub fn make_conformal_spherical_patch(
    radius: f64,
    yaw_half_rad: f64,
    pitch_half_rad: f64,
    segs_u: usize,
    segs_v: usize,
    radial_scale: f64,
    op_id: u32,
) -> PolyMesh {
    let r = radius.abs().max(1e-4) * radial_scale.max(0.5);
    let su = segs_u.clamp(2, 64);
    let sv = segs_v.clamp(2, 64);
    let mut grid = Vec::with_capacity(sv + 1);
    for iv in 0..=sv {
        let tv = iv as f64 / sv as f64;
        let pitch = pitch_half_rad * (1.0 - 2.0 * tv);
        let cp = pitch.cos();
        let sp = pitch.sin();
        let mut row = Vec::with_capacity(su + 1);
        for iu in 0..=su {
            let tu = iu as f64 / su as f64;
            let yaw = yaw_half_rad * (2.0 * tu - 1.0);
            let x = r * cp * yaw.sin();
            let y = -r * cp * yaw.cos();
            let z = r * sp;
            row.push(Vec3::new(x, y, z));
        }
        grid.push(row);
    }
    let mut m = PolyMesh::new();
    for row in &grid {
        for &p in row {
            m.add_vert(p);
        }
    }
    let cols = su + 1;
    for r_i in 0..sv {
        let v0 = r_i as f32 / sv as f32;
        let v1 = (r_i + 1) as f32 / sv as f32;
        for c_i in 0..su {
            let u0 = c_i as f32 / su as f32;
            let u1 = (c_i + 1) as f32 / su as f32;
            let a = r_i * cols + c_i;
            let b = r_i * cols + c_i + 1;
            let d = (r_i + 1) * cols + c_i;
            let e = (r_i + 1) * cols + c_i + 1;
            let fi = m.add_face([a, d, e, b].as_slice(), op_id, None);
            m.faces[fi].uvs = vec![[u0, v0], [u0, v1], [u1, v1], [u1, v0]];
        }
    }
    m
}

fn compute_ribbon_cross_sections(
    nodes: &[Vec3],
    widths: &[f64],
    thickness: f64,
    ref_normal: Vec3,
) -> Vec<[Vec3; 4]> {
    let n = nodes.len();
    let ref_n = if ref_normal.len_sq() > 1e-12 {
        ref_normal.normalized()
    } else {
        Vec3::new(0.0, -1.0, 0.0)
    };
    let half_t = 0.5 * thickness.abs().max(1e-4);
    let mut out = Vec::with_capacity(n);
    let mut prev_right = Vec3::X;
    for i in 0..n {
        let tangent = if i == 0 {
            nodes[1] - nodes[0]
        } else if i + 1 == n {
            nodes[n - 1] - nodes[n - 2]
        } else {
            nodes[i + 1] - nodes[i - 1]
        };
        let t = if tangent.len_sq() > 1e-12 {
            tangent.normalized()
        } else {
            Vec3::new(0.0, 0.0, -1.0)
        };
        let mut right = t.cross(ref_n);
        if right.len_sq() < 1e-10 {
            right = t.cross(Vec3::X);
        }
        if right.len_sq() < 1e-10 {
            right = prev_right;
        }
        right = right.normalized();
        if i > 0 && right.dot(prev_right) < 0.0 {
            right = -right;
        }
        prev_right = right;
        let normal = right.cross(t).normalized();
        let hw = 0.5 * widths.get(i).copied().unwrap_or(widths.last().copied().unwrap_or(0.1)).max(1e-4);
        let p = nodes[i];
        out.push([
            p - right * hw + normal * half_t,
            p + right * hw + normal * half_t,
            p + right * hw - normal * half_t,
            p - right * hw - normal * half_t,
        ]);
    }
    out
}

pub fn make_ribbon_from_chain(
    nodes: &[Vec3],
    widths: &[f64],
    thickness: f64,
    ref_normal: Vec3,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if nodes.len() < 2 {
        return Err("ribbon requires at least 2 chain nodes".into());
    }
    let sections = compute_ribbon_cross_sections(nodes, widths, thickness, ref_normal);
    let n = sections.len();
    let mut m = PolyMesh::new();
    for sec in &sections {
        for &p in sec {
            m.add_vert(p);
        }
    }

    let inv_n = 1.0 / (n - 1) as f32;
    for i in 0..(n - 1) {
        let a = i * 4;
        let b = (i + 1) * 4;
        let v0 = i as f32 * inv_n;
        let v1 = (i + 1) as f32 * inv_n;
        for k in 0..4 {
            let kn = (k + 1) % 4;
            let u0 = k as f32 * 0.25;
            let u1 = (k + 1) as f32 * 0.25;
            let fi = m.add_face([a + k, a + kn, b + kn, b + k].as_slice(), op_id, None);
            m.faces[fi].uvs = vec![[u0, v0], [u1, v0], [u1, v1], [u0, v1]];
        }
    }
    let f0 = m.add_face([0, 3, 2, 1].as_slice(), op_id, None);
    m.faces[f0].uvs = vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
    let last = (n - 1) * 4;
    let f1 = m.add_face([last, last + 1, last + 2, last + 3].as_slice(), op_id, None);
    m.faces[f1].uvs = vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
    m.ensure_outward_winding();
    Ok(m)
}

pub fn update_ribbon_from_chain_in_place(
    mesh: &mut PolyMesh,
    nodes: &[Vec3],
    widths: &[f64],
    thickness: f64,
    ref_normal: Vec3,
) -> Result<(), String> {
    if nodes.len() < 2 || mesh.verts.len() != nodes.len() * 4 {
        return Err("update_ribbon_from_chain_in_place: topology mismatch".into());
    }
    let sections = compute_ribbon_cross_sections(nodes, widths, thickness, ref_normal);
    for (i, sec) in sections.iter().enumerate() {
        let base = i * 4;
        mesh.verts[base] = sec[0];
        mesh.verts[base + 1] = sec[1];
        mesh.verts[base + 2] = sec[2];
        mesh.verts[base + 3] = sec[3];
    }
    Ok(())
}

pub fn apply_box_face_uvs(mesh: &mut PolyMesh) {
    if mesh.verts.is_empty() || mesh.faces.is_empty() {
        return;
    }
    let bb = mesh.aabb();
    let sz = bb.size();
    let inv_x = 1.0 / sz.x.max(1e-6);
    let inv_y = 1.0 / sz.y.max(1e-6);
    let inv_z = 1.0 / sz.z.max(1e-6);
    for fi in 0..mesh.faces.len() {
        let n = mesh.face_normal(fi);
        let ax = n.x.abs();
        let ay = n.y.abs();
        let az = n.z.abs();
        let uvs: Vec<[f32; 2]> = mesh.faces[fi]
            .verts
            .iter()
            .map(|&vi| {
                let p = mesh.verts[vi];
                let nx = ((p.x - bb.min.x) * inv_x) as f32;
                let ny = ((p.y - bb.min.y) * inv_y) as f32;
                let nz = ((p.z - bb.min.z) * inv_z) as f32;
                if az >= ax && az >= ay {
                    [nx, ny]
                } else if ay >= ax {
                    [nx, 1.0 - nz]
                } else {
                    [ny, 1.0 - nz]
                }
            })
            .collect();
        mesh.faces[fi].uvs = uvs;
    }
}

pub fn apply_spherical_uvs(mesh: &mut PolyMesh) {
    if mesh.verts.is_empty() || mesh.faces.is_empty() {
        return;
    }
    let bb = mesh.aabb();
    let c = bb.center();
    for fi in 0..mesh.faces.len() {
        let uvs: Vec<[f32; 2]> = mesh.faces[fi]
            .verts
            .iter()
            .map(|&vi| {
                let d = (mesh.verts[vi] - c).normalized();
                let u = (d.y.atan2(d.x) / (2.0 * PI) + 0.5) as f32;
                let v = (0.5 - d.z.clamp(-1.0, 1.0).asin() / PI) as f32;
                [u, v]
            })
            .collect();
        mesh.faces[fi].uvs = uvs;
    }
}

pub fn apply_planar_front_uvs(
    mesh: &mut PolyMesh,
    center: Vec3,
    x_half: f64,
    z_min: f64,
    z_max: f64,
    back_uv: [f32; 2],
) {
    let inv_xh = 1.0 / (2.0 * x_half.abs().max(1e-6));
    let inv_z = 1.0 / (z_max - z_min).abs().max(1e-6);
    for fi in 0..mesh.faces.len() {
        let uvs: Vec<[f32; 2]> = mesh.faces[fi]
            .verts
            .iter()
            .map(|&vi| {
                let p = mesh.verts[vi] - center;
                if p.y < 0.0 {
                    let u = ((p.x + x_half) * inv_xh).clamp(0.01, 0.99) as f32;
                    let v = ((z_max - p.z) * inv_z).clamp(0.01, 0.99) as f32;
                    [u, v]
                } else {
                    back_uv
                }
            })
            .collect();
        mesh.faces[fi].uvs = uvs;
    }
}

pub fn deform_radial_shrinkwrap(
    mesh: &PolyMesh,
    target_radius: f64,
    target_center: Vec3,
    strength: f64,
) -> PolyMesh {
    let mut out = mesh.clone();
    let r = target_radius.max(1e-4);
    let w = strength.clamp(0.0, 1.0);
    for v in &mut out.verts {
        let rel = *v - target_center;
        let len = rel.len();
        if len > 1e-6 {
            let projected = target_center + rel * (r / len);
            *v = *v * (1.0 - w) + projected * w;
        }
    }
    out.ensure_outward_winding();
    out
}

pub fn deform_cylindrical_shrinkwrap(mesh: &PolyMesh, min_radius: f64) -> PolyMesh {
    let mut out = mesh.clone();
    let min_r = min_radius.max(1e-4);
    for v in &mut out.verts {
        let r_xy = v.x.hypot(v.y);
        if r_xy > 1e-6 && r_xy < min_r {
            let s = min_r / r_xy;
            v.x *= s;
            v.y *= s;
        }
    }
    out.ensure_outward_winding();
    out
}

pub fn project_point_to_mesh(
    bvh: &crate::core::queries::bvh::MeshBvh,
    target_diag: f64,
    point: Vec3,
    offset: f64,
    max_dist: f64,
    ray_dir: Option<Vec3>,
) -> Option<(Vec3, Vec3)> {
    let max_d = if max_dist.is_finite() && max_dist > 0.0 {
        max_dist
    } else {
        target_diag.max(1.0) * 4.0
    };
    let max_d_sq = max_d * max_d;
    let dir_n = ray_dir.and_then(|d| {
        if d.len_sq() > 1e-12 {
            Some(d.normalized())
        } else {
            None
        }
    });
    let hit = if let Some(d) = dir_n {
        bvh.intersect_closest(point - d * max_d, d, 0.0, max_d * 2.0)
            .map(|h| (h.pos, h.shading_normal, h.geo_normal))
            .or_else(|| {
                bvh.nearest_point(point, max_d_sq)
                    .map(|cp| (cp.pos, cp.shading_normal, cp.geo_normal))
            })
    } else {
        bvh.nearest_point(point, max_d_sq)
            .map(|cp| (cp.pos, cp.shading_normal, cp.geo_normal))
    };
    hit.map(|(pos, sn, gn)| {
        let n = if sn.len_sq() > 1e-12 {
            sn.normalized()
        } else if gn.len_sq() > 1e-12 {
            gn.normalized()
        } else {
            Vec3::ZERO
        };
        (pos + n * offset, n)
    })
}

pub fn project_curve_to_mesh(
    target: &PolyMesh,
    points: &[Vec3],
    offset: f64,
    max_dist: f64,
    ray_dir: Option<Vec3>,
) -> Vec<Vec3> {
    if points.is_empty() || target.verts.is_empty() || target.faces.is_empty() {
        return points.to_vec();
    }
    let bvh = crate::core::queries::bvh::MeshBvh::build(target);
    let diag = target.aabb().size().len();
    points
        .iter()
        .map(|&p| {
            project_point_to_mesh(&bvh, diag, p, offset, max_dist, ray_dir)
                .map(|(q, _)| q)
                .unwrap_or(p)
        })
        .collect()
}

pub fn deform_mesh_shrinkwrap(
    mesh: &PolyMesh,
    target: &PolyMesh,
    offset: f64,
    strength: f64,
    max_dist: f64,
    ray_dir: Option<Vec3>,
    preserve_thickness: bool,
) -> PolyMesh {
    let mut out = mesh.clone();
    if out.verts.is_empty() || target.verts.is_empty() || target.faces.is_empty() {
        return out;
    }
    let w = strength.clamp(0.0, 1.0);
    if w <= 0.0 {
        return out;
    }
    let bvh = crate::core::queries::bvh::MeshBvh::build(target);
    let diag = target.aabb().size().len();
    let self_bvh = if preserve_thickness {
        Some(crate::core::queries::bvh::MeshBvh::build(mesh))
    } else {
        None
    };
    let self_diag = mesh.aabb().size().len().max(1e-3);
    let thick_axis = ray_dir
        .and_then(|d| {
            if d.len_sq() > 1e-12 {
                Some(d.normalized())
            } else {
                None
            }
        })
        .unwrap_or_else(|| {
            let delta = target.aabb().center() - mesh.aabb().center();
            if delta.len_sq() > 1e-12 {
                delta.normalized()
            } else {
                Vec3::new(0.0, 1.0, 0.0)
            }
        });
    for v in &mut out.verts {
        let p = *v;
        if let Some((hit_pos, n)) = project_point_to_mesh(&bvh, diag, p, 0.0, max_dist, ray_dir) {
            let local_t = if let Some(ref sbvh) = self_bvh {
                let reach = self_diag * 2.0;
                sbvh.intersect_closest(p + thick_axis * reach, -thick_axis, 0.0, reach * 2.0)
                    .map(|bh| (p - bh.pos).dot(-thick_axis).max(0.0))
                    .unwrap_or(0.0)
            } else {
                0.0
            };
            let target_pt = hit_pos + n * (offset + local_t);
            *v = p * (1.0 - w) + target_pt * w;
        }
    }
    out
}

pub fn deform_ellipsoid_recess(
    mesh: &PolyMesh,
    center: Vec3,
    radii: Vec3,
    dir: Vec3,
    depth: f64,
) -> PolyMesh {
    let mut out = mesh.clone();
    let d_dir = if dir.len_sq() > 1e-12 {
        dir.normalized()
    } else {
        return out;
    };
    let rx = radii.x.abs().max(1e-5);
    let ry = radii.y.abs().max(1e-5);
    let rz = radii.z.abs().max(1e-5);
    for v in &mut out.verts {
        let rel = *v - center;
        let q = (rel.x / rx).powi(2) + (rel.y / ry).powi(2) + (rel.z / rz).powi(2);
        if q < 1.0 {
            let falloff = (1.0 - q).powi(2);
            *v += d_dir * (depth * falloff);
        }
    }
    out.ensure_outward_winding();
    out
}

pub fn deform_halfspace_profile(
    mesh: &PolyMesh,
    origin: Vec3,
    plane_normal: Vec3,
    plane_offset: f64,
    clamp_ratio: f64,
    opposite_scale: Vec3,
) -> PolyMesh {
    let mut out = mesh.clone();
    let n = if plane_normal.len_sq() > 1e-12 {
        plane_normal.normalized()
    } else {
        return out;
    };
    let ratio = clamp_ratio.clamp(0.0, 1.0);
    for v in &mut out.verts {
        let mut rel = *v - origin;
        let d = rel.dot(n);
        if d > plane_offset {
            let excess = d - plane_offset;
            rel = rel - n * (excess * (1.0 - ratio));
        } else {
            rel = Vec3::new(
                rel.x * opposite_scale.x,
                rel.y * opposite_scale.y,
                rel.z * opposite_scale.z,
            );
        }
        *v = origin + rel;
    }
    out.ensure_outward_winding();
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::invariants::MeshInvariants;

    #[test]
    fn capsule_and_tapered_capsule_are_watertight_with_uvs() {
        let cap = make_capsule(0.25, 0.2, 1.2, 18, 5, true, 1);
        let inv = MeshInvariants::compute(&cap);
        assert!(inv.watertight, "capsule must be watertight: {inv:?}");
        assert!(cap.faces.iter().all(|f| f.uvs.len() == f.verts.len()));

        let limb = make_tapered_capsule(0.52, 0.44, 1.0, 16, 4, 2);
        let inv2 = MeshInvariants::compute(&limb);
        assert!(inv2.watertight, "tapered capsule must be watertight: {inv2:?}");
        let bb = limb.aabb();
        assert!(bb.min.z >= -1e-6 && bb.max.z <= 1.0 + 1e-6, "limb z bounds={:?}", bb);
    }

    #[test]
    fn open_sheet_conformal_patch_and_dynamic_ribbon_work() {
        let mut grid = Vec::new();
        for r in 0..4 {
            let mut row = Vec::new();
            for c in 0..5 {
                row.push(Vec3::new(c as f64 * 0.2, r as f64 * 0.2, 0.0));
            }
            grid.push(row);
        }
        let sheet = make_open_sheet(&grid, false, 1).expect("open sheet");
        assert_eq!(sheet.verts.len(), 20);
        assert_eq!(sheet.faces.len(), 12);
        assert!(sheet.faces.iter().all(|f| f.uvs.len() == 4));

        let patch = make_conformal_spherical_patch(1.0, 0.9, 0.75, 12, 12, 1.014, 2);
        assert_eq!(patch.faces.len(), 144);
        assert!(patch.verts.iter().all(|v| v.y < 0.0), "patch should face -Y (Z-up forward)");

        let nodes = vec![
            Vec3::new(0.0, 0.0, 1.0),
            Vec3::new(0.0, 0.3, 0.7),
            Vec3::new(0.0, 0.6, 0.4),
            Vec3::new(0.0, 0.9, 0.1),
        ];
        let widths = vec![0.12, 0.10, 0.08, 0.06];
        let mut ribbon = make_ribbon_from_chain(&nodes, &widths, 0.02, Vec3::new(0.0, -1.0, 0.0), 3)
            .expect("ribbon");
        let inv = MeshInvariants::compute(&ribbon);
        assert!(inv.watertight, "ribbon must be watertight: {inv:?}");

        let moved_nodes: Vec<Vec3> = nodes.iter().map(|p| *p + Vec3::new(0.15, 0.0, 0.0)).collect();
        update_ribbon_from_chain_in_place(&mut ribbon, &moved_nodes, &widths, 0.02, Vec3::new(0.0, -1.0, 0.0))
            .expect("in-place update");
        assert!(ribbon.aabb().center().x > 0.1);
    }
}
