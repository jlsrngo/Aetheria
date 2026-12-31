
use crate::math::Vec3;
use crate::mesh::PolyMesh;
use std::cell::RefCell;
use std::f64::consts::PI;
use std::sync::Arc;

fn mesh_bvh_fingerprint(mesh: &PolyMesh) -> (u64, u64) {
    let mut h1: u64 = 0xcbf2_9ce4_8422_2325 ^ (mesh.verts.len() as u64);
    let mut h2: u64 = 0x1000_0000_01b3_u64.wrapping_mul(mesh.faces.len() as u64 + 1);
    for v in &mesh.verts {
        let bx = v.x.to_bits();
        let by = v.y.to_bits();
        let bz = v.z.to_bits();
        h1 = (h1 ^ bx).wrapping_mul(0x0000_0100_0000_01b3);
        h1 = (h1 ^ by).wrapping_mul(0x0000_0100_0000_01b3);
        h1 = (h1 ^ bz).wrapping_mul(0x0000_0100_0000_01b3);
        h2 = h2.rotate_left(7) ^ bx.wrapping_add(by.rotate_left(21)).wrapping_add(bz.rotate_left(43));
    }
    for f in &mesh.faces {
        h2 = (h2 ^ (f.verts.len() as u64)).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        for &vi in &f.verts {
            h2 = h2.rotate_left(5) ^ (vi as u64);
        }
    }
    (h1, h2)
}

fn cached_mesh_bvh(mesh: &PolyMesh) -> Arc<crate::core::queries::bvh::MeshBvh> {
    type Entry = (u64, u64, usize, usize, Arc<crate::core::queries::bvh::MeshBvh>);
    thread_local! {
        static CACHE: RefCell<Vec<Entry>> = const { RefCell::new(Vec::new()) };
    }
    let (h1, h2) = mesh_bvh_fingerprint(mesh);
    let nv = mesh.verts.len();
    let nf = mesh.faces.len();
    CACHE.with(|cell| {
        let mut list = cell.borrow_mut();
        if let Some(pos) = list
            .iter()
            .position(|e| e.0 == h1 && e.1 == h2 && e.2 == nv && e.3 == nf)
        {
            let entry = list.remove(pos);
            let arc = Arc::clone(&entry.4);
            list.insert(0, entry);
            return arc;
        }
        let bvh = Arc::new(crate::core::queries::bvh::MeshBvh::build(mesh));
        list.insert(0, (h1, h2, nv, nf, Arc::clone(&bvh)));
        if list.len() > 8 {
            list.truncate(8);
        }
        bvh
    })
}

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
    let bvh = cached_mesh_bvh(target);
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
    let bvh = cached_mesh_bvh(target);
    let diag = target.aabb().size().len();
    let self_bvh = if preserve_thickness {
        Some(cached_mesh_bvh(mesh))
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

pub fn resolve_bbox_point(target: &PolyMesh, p: Vec3, bbox_relative: bool) -> Vec3 {
    if !bbox_relative || target.verts.is_empty() {
        return p;
    }
    let bb = target.aabb();
    let c = bb.center();
    let h = (bb.max - bb.min) * 0.5;
    Vec3::new(c.x + p.x * h.x, c.y + p.y * h.y, c.z + p.z * h.z)
}

pub fn subdivide_polyline_pinned(points: &[Vec3], iterations: usize, closed: bool) -> Vec<Vec3> {
    let iters = iterations.min(4);
    if iters == 0 || points.len() < 3 {
        return points.to_vec();
    }
    let mut cur = points.to_vec();
    for _ in 0..iters {
        let n = cur.len();
        if n < 3 || n > 120 {
            break;
        }
        let mut next = Vec::with_capacity(n * 2);
        if closed {
            for i in 0..n {
                let a = cur[i];
                let b = cur[(i + 1) % n];
                next.push(a * 0.75 + b * 0.25);
                next.push(a * 0.25 + b * 0.75);
            }
        } else {
            next.push(cur[0]);
            for i in 0..(n - 1) {
                let a = cur[i];
                let b = cur[i + 1];
                next.push(a * 0.75 + b * 0.25);
                next.push(a * 0.25 + b * 0.75);
            }
            next.push(cur[n - 1]);
        }
        cur = next;
    }
    cur
}

fn rotate_vec_to_dir(v: Vec3, from_n: Vec3, to_n: Vec3) -> Vec3 {
    let dot = from_n.dot(to_n).clamp(-1.0, 1.0);
    if dot > 1.0 - 1e-9 {
        return v;
    }
    if dot < -1.0 + 1e-9 {
        let ortho = if from_n.x.abs() < 0.9 {
            Vec3::X.cross(from_n).normalized()
        } else {
            Vec3::Y.cross(from_n).normalized()
        };
        return ortho * (2.0 * v.dot(ortho)) - v;
    }
    let axis = from_n.cross(to_n).normalized();
    let angle = dot.acos();
    let (s, c) = angle.sin_cos();
    v * c + axis.cross(v) * s + axis * (axis.dot(v) * (1.0 - c))
}

fn place_single_on_surface(
    mesh: &PolyMesh,
    bvh: &crate::core::queries::bvh::MeshBvh,
    target_diag: f64,
    anchor: Vec3,
    offset: f64,
    max_dist: f64,
    ray_dir: Option<Vec3>,
    align_normal: bool,
    align_axis: Vec3,
) -> PolyMesh {
    let mut out = mesh.clone();
    let (hit_pos, hit_n) = project_point_to_mesh(bvh, target_diag, anchor, offset, max_dist, ray_dir)
        .unwrap_or((anchor, Vec3::new(0.0, -1.0, 0.0)));
    let from_n = if align_axis.len_sq() > 1e-12 {
        align_axis.normalized()
    } else {
        Vec3::new(0.0, -1.0, 0.0)
    };
    let to_n = if hit_n.len_sq() > 1e-12 {
        hit_n.normalized()
    } else {
        from_n
    };
    for v in &mut out.verts {
        let rotated = if align_normal {
            rotate_vec_to_dir(*v, from_n, to_n)
        } else {
            *v
        };
        *v = rotated + hit_pos;
    }
    out
}

pub fn place_mesh_on_surface(
    mesh: &PolyMesh,
    target: &PolyMesh,
    at: Vec3,
    bbox_relative: bool,
    ray_dir: Option<Vec3>,
    offset: f64,
    align_normal: bool,
    align_axis: Vec3,
    mirror_x: bool,
    max_dist: f64,
) -> PolyMesh {
    if mesh.verts.is_empty() || target.verts.is_empty() || target.faces.is_empty() {
        return mesh.clone();
    }
    let bvh = cached_mesh_bvh(target);
    let diag = target.aabb().size().len();
    let anchor = resolve_bbox_point(target, at, bbox_relative);
    let mut out = place_single_on_surface(
        mesh,
        &bvh,
        diag,
        anchor,
        offset,
        max_dist,
        ray_dir,
        align_normal,
        align_axis,
    );
    if mirror_x && at.x.abs() > 1e-7 {
        let mir_at = Vec3::new(-at.x, at.y, at.z);
        let mir_anchor = resolve_bbox_point(target, mir_at, bbox_relative);
        let mir_ray = ray_dir.map(|d| Vec3::new(-d.x, d.y, d.z));
        let mut mir_src = mesh.clone();
        for v in &mut mir_src.verts {
            v.x = -v.x;
        }
        for f in &mut mir_src.faces {
            f.verts.reverse();
            if !f.uvs.is_empty() {
                f.uvs.reverse();
            }
        }
        let mir_placed = place_single_on_surface(
            &mir_src,
            &bvh,
            diag,
            mir_anchor,
            offset,
            max_dist,
            mir_ray,
            align_normal,
            Vec3::new(-align_axis.x, align_axis.y, align_axis.z),
        );
        out.append_mesh(&mir_placed);
    }
    out
}

fn project_curve_to_mesh_ramped(
    target: &PolyMesh,
    points: &[Vec3],
    off_start: f64,
    off_end: f64,
    max_dist: f64,
    ray_dir: Option<Vec3>,
) -> Vec<Vec3> {
    if points.is_empty() || target.verts.is_empty() || target.faces.is_empty() {
        return points.to_vec();
    }
    let bvh = cached_mesh_bvh(target);
    let diag = target.aabb().size().len();
    let n = points.len();
    points
        .iter()
        .enumerate()
        .map(|(i, &p)| {
            let t = if n <= 1 {
                0.0
            } else {
                (i as f64) / ((n - 1) as f64)
            };
            let off = off_start + (off_end - off_start) * t;
            project_point_to_mesh(&bvh, diag, p, off, max_dist, ray_dir)
                .map(|(q, _)| q)
                .unwrap_or(p)
        })
        .collect()
}

fn fair_and_decimate_curve(points: &[Vec3], closed: bool, max_r: f64) -> Vec<Vec3> {
    if points.len() <= 2 {
        return points.to_vec();
    }
    let mut cur = points.to_vec();
    for _ in 0..2 {
        let n = cur.len();
        let mut next = cur.clone();
        if closed {
            for i in 0..n {
                let prev = cur[(i + n - 1) % n];
                let mid = cur[i];
                let nxt = cur[(i + 1) % n];
                next[i] = mid * 0.5 + (prev + nxt) * 0.25;
            }
        } else {
            for i in 1..(n - 1) {
                next[i] = cur[i] * 0.5 + (cur[i - 1] + cur[i + 1]) * 0.25;
            }
        }
        cur = next;
    }
    let min_seg = (max_r * 0.55).max(1e-4);
    let min_seg_sq = min_seg * min_seg;
    if closed {
        let mut out = Vec::with_capacity(cur.len());
        out.push(cur[0]);
        for &p in &cur[1..] {
            if (p - *out.last().unwrap()).len_sq() >= min_seg_sq {
                out.push(p);
            }
        }
        if out.len() >= 3 && (*out.last().unwrap() - out[0]).len_sq() < min_seg_sq {
            out.pop();
        }
        if out.len() >= 3 {
            return out;
        }
        return cur;
    }
    let end_pt = *cur.last().unwrap();
    let mut out = Vec::with_capacity(cur.len());
    out.push(cur[0]);
    for &p in &cur[1..(cur.len() - 1)] {
        if (p - *out.last().unwrap()).len_sq() >= min_seg_sq
            && (end_pt - p).len_sq() >= min_seg_sq
        {
            out.push(p);
        }
    }
    out.push(end_pt);
    out
}

pub fn make_surface_tube(
    target: &PolyMesh,
    points: &[Vec3],
    bbox_relative: bool,
    ray_dir: Option<Vec3>,
    offset_start: f64,
    offset_end: f64,
    subdivide_path: usize,
    radius: f64,
    r_start: f64,
    r_end: f64,
    mid_scale: f64,
    aspect: f64,
    segs: usize,
    closed: bool,
    mirror_x: bool,
    max_dist: f64,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if points.len() < 2 {
        return Err("surface_tube requires at least 2 points".into());
    }
    let max_r = (radius * mid_scale.abs().max(0.05))
        .max(r_start)
        .max(r_end)
        * aspect.abs().max(1.0);
    let resolved: Vec<Vec3> = points
        .iter()
        .map(|&p| resolve_bbox_point(target, p, bbox_relative))
        .collect();
    let smooth_pts = subdivide_polyline_pinned(&resolved, subdivide_path, closed);
    let projected = fair_and_decimate_curve(
        &project_curve_to_mesh_ramped(target, &smooth_pts, offset_start, offset_end, max_dist, ray_dir),
        closed,
        max_r,
    );
    let mut out = crate::core::primitives::make_tube_ex(
        &projected,
        radius,
        r_start,
        r_end,
        mid_scale,
        aspect,
        segs,
        closed,
        op_id,
    )?;
    if mirror_x && points.iter().any(|p| p.x.abs() > 1e-7) {
        let mir_pts: Vec<Vec3> = points
            .iter()
            .map(|&p| resolve_bbox_point(target, Vec3::new(-p.x, p.y, p.z), bbox_relative))
            .collect();
        let mir_smooth = subdivide_polyline_pinned(&mir_pts, subdivide_path, closed);
        let mir_ray = ray_dir.map(|d| Vec3::new(-d.x, d.y, d.z));
        let mir_proj = fair_and_decimate_curve(
            &project_curve_to_mesh_ramped(
                target,
                &mir_smooth,
                offset_start,
                offset_end,
                max_dist,
                mir_ray,
            ),
            closed,
            max_r,
        );
        let mir_tube = crate::core::primitives::make_tube_ex(
            &mir_proj,
            radius,
            r_start,
            r_end,
            mid_scale,
            aspect,
            segs,
            closed,
            op_id,
        )?;
        out.append_mesh(&mir_tube);
    }
    Ok(out)
}

pub fn deform_surface_recess(
    mesh: &PolyMesh,
    at: Vec3,
    bbox_relative: bool,
    ray_dir: Option<Vec3>,
    radii: Vec3,
    push_dir: Option<Vec3>,
    depth: f64,
    mirror_x: bool,
    max_dist: f64,
) -> PolyMesh {
    if mesh.verts.is_empty() || mesh.faces.is_empty() {
        return mesh.clone();
    }
    let bvh = cached_mesh_bvh(mesh);
    let diag = mesh.aabb().size().len();
    let anchor = resolve_bbox_point(mesh, at, bbox_relative);
    let (hit_pos, hit_n) = project_point_to_mesh(&bvh, diag, anchor, 0.0, max_dist, ray_dir)
        .unwrap_or((anchor, Vec3::new(0.0, -1.0, 0.0)));
    let d1 = push_dir.unwrap_or_else(|| {
        if hit_n.len_sq() > 1e-12 {
            -hit_n.normalized()
        } else {
            Vec3::new(0.0, 1.0, 0.0)
        }
    });
    let mut out = deform_ellipsoid_recess(mesh, hit_pos, radii, d1, depth);
    if mirror_x && at.x.abs() > 1e-7 {
        let mir_at = Vec3::new(-at.x, at.y, at.z);
        let mir_anchor = resolve_bbox_point(mesh, mir_at, bbox_relative);
        let mir_ray = ray_dir.map(|d| Vec3::new(-d.x, d.y, d.z));
        let (mpos, mn) = project_point_to_mesh(&bvh, diag, mir_anchor, 0.0, max_dist, mir_ray)
            .unwrap_or((mir_anchor, Vec3::new(0.0, -1.0, 0.0)));
        let d2 = push_dir
            .map(|d| Vec3::new(-d.x, d.y, d.z))
            .unwrap_or_else(|| {
                if mn.len_sq() > 1e-12 {
                    -mn.normalized()
                } else {
                    Vec3::new(0.0, 1.0, 0.0)
                }
            });
        out = deform_ellipsoid_recess(&out, mpos, radii, d2, depth);
    }
    out
}


#[path = "surfaces_organic.rs"]
mod surfaces_organic;
pub use self::surfaces_organic::{
    deform_plane_trim, deform_surface_sculpt, make_strand_cluster, make_surface_ribbon,
};
