use crate::math::Vec3;
use crate::mesh::PolyMesh;
use smallvec::{smallvec, SmallVec};

const CC0_HAIR_SHORT_OBJ: &str = include_str!("../../../../assets/cc0_hair_short.obj");

fn snap_to_surface(target: &PolyMesh, verts: &[Vec3], normals: &[Vec3], p: Vec3, offset: f64) -> (Vec3, Vec3) {
    let mut best_i = 0usize;
    let mut best_d2 = f64::INFINITY;
    for (i, &v) in verts.iter().enumerate() {
        let d2 = (v - p).dot(v - p);
        if d2 < best_d2 {
            best_d2 = d2;
            best_i = i;
        }
    }
    let _ = target;
    let n = normals[best_i];
    let nl = n.len();
    let unit_n = if nl > 1e-9 { n * (1.0 / nl) } else { Vec3::new(0.0, -1.0, 0.0) };
    (verts[best_i] + unit_n * offset, unit_n)
}

fn add_ribbon(
    out: &mut PolyMesh,
    pts: &[(Vec3, Vec3)],
    half_width_root: f64,
    half_width_tip: f64,
    thickness: f64,
    op_id: u32,
) {
    if pts.len() < 2 {
        return;
    }
    let n = pts.len();
    let mut left_top = Vec::with_capacity(n);
    let mut right_top = Vec::with_capacity(n);
    let mut left_bot = Vec::with_capacity(n);
    let mut right_bot = Vec::with_capacity(n);

    for i in 0..n {
        let t = (i as f64) / ((n - 1) as f64);
        let hw = half_width_root * (1.0 - t) + half_width_tip * t;
        let th = thickness * (1.0 - 0.55 * t);
        let (pos, nrm) = pts[i];
        let dir = if i + 1 < n {
            pts[i + 1].0 - pos
        } else {
            pos - pts[i - 1].0
        };
        let side_raw = dir.cross(nrm);
        let sl = side_raw.len();
        let side = if sl > 1e-9 {
            side_raw * (1.0 / sl)
        } else {
            Vec3::new(1.0, 0.0, 0.0)
        };
        left_top.push(out.add_vert(pos + side * hw + nrm * th));
        right_top.push(out.add_vert(pos - side * hw + nrm * th));
        left_bot.push(out.add_vert(pos + side * hw));
        right_bot.push(out.add_vert(pos - side * hw));
    }

    for i in 0..(n - 1) {
        out.add_face(smallvec![left_top[i], right_top[i], right_top[i + 1], left_top[i + 1]], op_id, None);
        out.add_face(smallvec![right_bot[i], left_bot[i], left_bot[i + 1], right_bot[i + 1]], op_id, None);
        out.add_face(smallvec![left_bot[i], left_top[i], left_top[i + 1], left_bot[i + 1]], op_id, None);
        out.add_face(smallvec![right_top[i], right_bot[i], right_bot[i + 1], right_top[i + 1]], op_id, None);
    }
    out.add_face(smallvec![left_bot[0], right_bot[0], right_top[0], left_top[0]], op_id, None);
    let last = n - 1;
    out.add_face(smallvec![left_top[last], right_top[last], right_bot[last], left_bot[last]], op_id, None);
}

fn compute_vertex_normals(mesh: &PolyMesh) -> Vec<Vec3> {
    let mut vn = vec![Vec3::ZERO; mesh.verts.len()];
    for f in &mesh.faces {
        if f.verts.len() < 3 {
            continue;
        }
        let a = mesh.verts[f.verts[0]];
        let b = mesh.verts[f.verts[1]];
        let c = mesh.verts[f.verts[2]];
        let fnrm = (b - a).cross(c - a);
        for &vi in &f.verts {
            vn[vi] = vn[vi] + fnrm;
        }
    }
    for n in &mut vn {
        let l = n.len();
        if l > 1e-12 {
            *n = *n * (1.0 / l);
        }
    }
    vn
}

fn head_scalp_frame(head: &PolyMesh) -> (Vec3, Vec3) {
    let aabb = head.aabb();
    let cx = 0.5 * (aabb.min.x + aabb.max.x);
    let cy = aabb.min.y + 0.52 * (aabb.max.y - aabb.min.y);
    let cz = aabb.min.z + 0.72 * (aabb.max.z - aabb.min.z);
    let r = Vec3::new(
        (0.45 * (aabb.max.x - aabb.min.x)).max(0.06),
        (0.46 * (aabb.max.y - aabb.min.y)).max(0.07),
        (0.28 * (aabb.max.z - aabb.min.z)).max(0.07),
    );
    (Vec3::new(cx, cy, cz), r)
}

pub fn make_head_hair_strands(head: &PolyMesh, part_side: f64, op_id: u32) -> Result<PolyMesh, String> {
    if head.verts.is_empty() {
        return Err("head_hair requires non-empty head mesh".into());
    }
    let vn = compute_vertex_normals(head);
    let (center, rad) = head_scalp_frame(head);
    let part = part_side.clamp(-1.0, 1.0) * 0.38;

    let mut out = PolyMesh::new();

    let rows = 14usize;
    let cols = 22usize;
    for ri in 0..rows {
        let v = (ri as f64) / ((rows - 1) as f64);
        let z_root = center.z + rad.z * (0.14 + 0.78 * (1.0 - v));
        for ci in 0..cols {
            let u = -1.0 + 2.0 * (ci as f64) / ((cols - 1) as f64);
            let angle = u * 1.65;
            let sy = -angle.cos() * rad.y * 0.98;
            let seed = ((ri * 31 + ci * 17) as f64 * 0.73).sin();
            let sweep_dir = if u >= part { 1.0 } else { -1.0 };
            let lift = 0.0012 + 0.0022 * (1.0 - v) + 0.0008 * seed;

            let mut pts = Vec::with_capacity(8);
            for k in 0..8 {
                let t = (k as f64) / 7.0;
                let a = angle + sweep_dir * (0.22 * t) + 0.02 * seed * t;
                let px = center.x + a.sin() * rad.x * (1.02 + 0.02 * t);
                let py = center.y + sy + rad.y * (0.85 * t);
                let pz = z_root + rad.z * (0.18 * t * (1.0 - v * 0.6) - 0.14 * t * t);
                let raw = Vec3::new(px, py, pz);
                let (snapped, nrm) = snap_to_surface(head, &head.verts, &vn, raw, lift);
                pts.push((snapped, nrm));
            }
            let hw = 0.0085 + 0.002 * (0.5 + 0.5 * seed);
            let th = 0.0042 + 0.0012 * (1.0 - v);
            add_ribbon(&mut out, &pts, hw, hw * 0.18, th, op_id);
        }
    }

    let side_rows = 8usize;
    for side in [-1.0_f64, 1.0_f64] {
        for ri in 0..side_rows {
            let v = (ri as f64) / ((side_rows - 1) as f64);
            let y_base = center.y - rad.y * 0.30 + rad.y * 1.10 * v;
            let z_top = center.z + rad.z * 0.52;
            let mut pts = Vec::with_capacity(6);
            for k in 0..6 {
                let t = (k as f64) / 5.0;
                let raw = Vec3::new(
                    center.x + side * rad.x * 1.00,
                    y_base + rad.y * 0.22 * t,
                    z_top - rad.z * 0.78 * t,
                );
                let (snapped, nrm) = snap_to_surface(head, &head.verts, &vn, raw, 0.0018);
                pts.push((snapped, nrm));
            }
            add_ribbon(&mut out, &pts, 0.009, 0.0022, 0.0040, op_id);
        }
    }

    let back_cols = 20usize;
    for ci in 0..back_cols {
        let u = -1.0 + 2.0 * (ci as f64) / ((back_cols - 1) as f64);
        let a = u * 1.35;
        let mut pts = Vec::with_capacity(7);
        for k in 0..7 {
            let t = (k as f64) / 6.0;
            let raw = Vec3::new(
                center.x + a.sin() * rad.x * 0.96,
                center.y + a.cos() * rad.y * 1.02,
                center.z + rad.z * (0.85 - 1.35 * t),
            );
            let (snapped, nrm) = snap_to_surface(head, &head.verts, &vn, raw, 0.0020);
            pts.push((snapped, nrm));
        }
        add_ribbon(&mut out, &pts, 0.010, 0.0025, 0.0042, op_id);
    }

    out.smooth_angle_deg = Some(75.0);
    out.weighted_normals = true;
    Ok(out)
}

pub fn make_head_hair_cc0_short(head: &PolyMesh, subsurf_levels: usize, op_id: u32) -> Result<PolyMesh, String> {
    if head.verts.is_empty() {
        return Err("head_hair requires non-empty head mesh".into());
    }
    let mut mesh = PolyMesh::new();
    for line in CC0_HAIR_SHORT_OBJ.lines() {
        let mut it = line.split_whitespace();
        match it.next() {
            Some("v") => {
                let (Some(xs), Some(ys), Some(zs)) = (it.next(), it.next(), it.next()) else {
                    continue;
                };
                let (Ok(x), Ok(y), Ok(z)) = (xs.parse::<f64>(), ys.parse::<f64>(), zs.parse::<f64>()) else {
                    continue;
                };
                mesh.add_vert(Vec3::new(x, y, z));
            }
            Some("f") => {
                let mut face: SmallVec<[usize; 4]> = SmallVec::new();
                for tok in it {
                    let idx_s = tok.split('/').next().unwrap_or(tok);
                    if let Ok(idx_1) = idx_s.parse::<usize>() {
                        if idx_1 >= 1 && idx_1 <= mesh.verts.len() {
                            face.push(idx_1 - 1);
                        }
                    }
                }
                if face.len() >= 3 {
                    mesh.add_face(face, op_id, None);
                }
            }
            _ => {}
        }
    }
    if mesh.verts.is_empty() || mesh.faces.is_empty() {
        return Err("failed to parse embedded cc0_hair_short.obj".into());
    }

    let aabb = head.aabb();
    let h = (aabb.max.z - aabb.min.z).max(1e-6);
    let z_cut = aabb.min.z + 0.50 * h;
    let mut c_min = Vec3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY);
    let mut c_max = Vec3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
    let mut found = false;
    for &v in &head.verts {
        if v.z >= z_cut {
            c_min.x = c_min.x.min(v.x);
            c_min.y = c_min.y.min(v.y);
            c_min.z = c_min.z.min(v.z);
            c_max.x = c_max.x.max(v.x);
            c_max.y = c_max.y.max(v.y);
            c_max.z = c_max.z.max(v.z);
            found = true;
        }
    }
    if found {
        let ref_min = Vec3::new(-0.0879, -0.1608, 0.1400);
        let ref_max = Vec3::new(0.0879, 0.0392, 0.2841);
        let ref_size = Vec3::new(
            (ref_max.x - ref_min.x).max(1e-6),
            (ref_max.y - ref_min.y).max(1e-6),
            (ref_max.z - ref_min.z).max(1e-6),
        );
        let cur_size = Vec3::new(
            (c_max.x - c_min.x).max(1e-6),
            (c_max.y - c_min.y).max(1e-6),
            (c_max.z - c_min.z).max(1e-6),
        );
        let sx = (cur_size.x / ref_size.x) * 1.055;
        let sy = (cur_size.y / ref_size.y) * 1.060;
        let sz = (cur_size.z / ref_size.z) * 1.025;
        let ref_cx = 0.5 * (ref_min.x + ref_max.x);
        let ref_cy = 0.5 * (ref_min.y + ref_max.y);
        let cur_cx = 0.5 * (c_min.x + c_max.x);
        let cur_cy = 0.5 * (c_min.y + c_max.y);
        let top_gap = 0.0085 * (h / 0.2841);
        for v in &mut mesh.verts {
            v.x = cur_cx + (v.x - ref_cx) * sx;
            v.y = cur_cy + (v.y - ref_cy) * sy;
            v.z = c_max.z + top_gap + (v.z - ref_max.z) * sz;
        }
    }

    mesh.smooth_angle_deg = Some(75.0);
    mesh.weighted_normals = true;
    let out = if subsurf_levels > 0 {
        let mut s = crate::core::ops::subsurf_catmull_clark(&mesh, subsurf_levels.min(2), op_id);
        s.smooth_angle_deg = Some(75.0);
        s.weighted_normals = true;
        s
    } else {
        mesh
    };
    Ok(out)
}

fn eye_ring_color(phi: f64, theta: f64) -> [f32; 4] {
    let catch_dphi = (phi - 0.165) / 0.055;
    let catch_dth = (theta - 0.72).sin().atan2((theta - 0.72).cos()) / 0.42;
    let catch_r2 = catch_dphi * catch_dphi + catch_dth * catch_dth;
    if catch_r2 < 1.0 {
        let w = (1.0 - catch_r2).clamp(0.0, 1.0) as f32;
        return [
            (0.95 + 0.05 * w).clamp(0.0, 1.0),
            (0.96 + 0.04 * w).clamp(0.0, 1.0),
            1.0,
            1.0,
        ];
    }
    if phi <= 0.146 {
        [0.03, 0.03, 0.04, 1.0]
    } else if phi <= 0.345 {
        let u = ((phi - 0.146) / (0.345 - 0.146)).clamp(0.0, 1.0);
        let fiber = 0.06 * (theta * 14.0).sin() + 0.04 * (theta * 23.0 + 1.1).cos();
        let inner = (1.0 - u).powf(1.6);
        let r = (0.17 + 0.18 * inner + fiber * 0.4).clamp(0.06, 0.55) as f32;
        let g = (0.30 + 0.16 * inner + fiber * 0.5).clamp(0.10, 0.65) as f32;
        let b = (0.44 + 0.12 * inner + fiber * 0.6).clamp(0.16, 0.78) as f32;
        [r, g, b, 1.0]
    } else if phi <= 0.388 {
        [0.10, 0.16, 0.23, 1.0]
    } else {
        let edge = ((phi - 0.388) / 1.4).clamp(0.0, 1.0) as f32;
        [
            0.98 - 0.06 * edge,
            0.97 - 0.10 * edge,
            0.96 - 0.11 * edge,
            1.0,
        ]
    }
}

fn append_anatomical_eyeball(
    out: &mut PolyMesh,
    center: Vec3,
    eye_r: f64,
    op_id: u32,
) {
    let segs = 28usize;
    let phis: [f64; 13] = [
        0.075, 0.142, 0.150, 0.220, 0.290, 0.340, 0.352, 0.385, 0.405, 0.68, 1.15, 1.85, 2.55,
    ];
    let n_rings = phis.len();

    let front_pole = out.add_vert(Vec3::new(center.x, center.y - eye_r, center.z));
    let mut rings: Vec<Vec<usize>> = Vec::with_capacity(n_rings);
    for &phi in &phis {
        let (sp, cp) = phi.sin_cos();
        let mut ring = Vec::with_capacity(segs);
        for j in 0..segs {
            let theta = 2.0 * std::f64::consts::PI * (j as f64) / (segs as f64);
            let (st, ct) = theta.sin_cos();
            let p = Vec3::new(
                center.x + eye_r * sp * ct,
                center.y - eye_r * cp,
                center.z + eye_r * sp * st,
            );
            ring.push(out.add_vert(p));
        }
        rings.push(ring);
    }
    let back_pole = out.add_vert(Vec3::new(center.x, center.y + eye_r, center.z));

    let push_colored = |out: &mut PolyMesh,
                        verts: SmallVec<[usize; 4]>,
                        cols: SmallVec<[[f32; 4]; 4]>,
                        uvs: SmallVec<[[f32; 2]; 4]>,
                        mat_id: u16| {
        let fi = out.faces.len();
        out.add_face(verts, op_id, None);
        out.faces[fi].colors = cols.to_vec();
        out.faces[fi].uvs = uvs.to_vec();
        out.faces[fi].mat_id = mat_id;
    };

    let mat_for_phi = |phi_mid: f64| -> u16 {
        if phi_mid <= 0.146 {
            2
        } else if phi_mid <= 0.388 {
            1
        } else {
            0
        }
    };

    let pi_f = std::f64::consts::PI;
    for j in 0..segs {
        let nj = (j + 1) % segs;
        let u0 = (j as f32) / (segs as f32);
        let u1 = ((j + 1) as f32) / (segs as f32);
        let v0 = (phis[0] / pi_f) as f32;
        let th0 = 2.0 * pi_f * (j as f64) / (segs as f64);
        let th1 = 2.0 * pi_f * (nj as f64) / (segs as f64);
        let c_pole = eye_ring_color(0.0, 0.5 * (th0 + th1));
        let c0 = eye_ring_color(phis[0], th0);
        let c1 = eye_ring_color(phis[0], th1);
        push_colored(
            out,
            smallvec![front_pole, rings[0][nj], rings[0][j]],
            smallvec![c_pole, c1, c0],
            smallvec![[0.5 * (u0 + u1), 0.0], [u1, v0], [u0, v0]],
            2,
        );
    }

    for r in 0..(n_rings - 1) {
        let phi0 = phis[r];
        let phi1 = phis[r + 1];
        let phi_mid = 0.5 * (phi0 + phi1);
        let mid = mat_for_phi(phi_mid);
        let v0 = (phi0 / pi_f) as f32;
        let v1 = (phi1 / pi_f) as f32;
        for j in 0..segs {
            let nj = (j + 1) % segs;
            let u0 = (j as f32) / (segs as f32);
            let u1 = ((j + 1) as f32) / (segs as f32);
            let th0 = 2.0 * pi_f * (j as f64) / (segs as f64);
            let th1 = 2.0 * pi_f * (nj as f64) / (segs as f64);
            let c00 = eye_ring_color(phi_mid, th0);
            let c01 = eye_ring_color(phi_mid, th1);
            push_colored(
                out,
                smallvec![rings[r][j], rings[r][nj], rings[r + 1][nj], rings[r + 1][j]],
                smallvec![c00, c01, c01, c00],
                smallvec![[u0, v0], [u1, v0], [u1, v1], [u0, v1]],
                mid,
            );
        }
    }

    let last = n_rings - 1;
    let v_last = (phis[last] / pi_f) as f32;
    let c_back = eye_ring_color(pi_f, 0.0);
    for j in 0..segs {
        let nj = (j + 1) % segs;
        let u0 = (j as f32) / (segs as f32);
        let u1 = ((j + 1) as f32) / (segs as f32);
        push_colored(
            out,
            smallvec![back_pole, rings[last][j], rings[last][nj]],
            smallvec![c_back, c_back, c_back],
            smallvec![[0.5 * (u0 + u1), 1.0], [u0, v_last], [u1, v_last]],
            0,
        );
    }
}

fn detect_eye_socket_zy(
    head: &PolyMesh,
    ex: f64,
    frame: &crate::core::primitives::head_zones::HeadZoneFrame,
    y_start: f64,
    z_floor: f64,
    fallback_z: f64,
    fallback_lid_y: f64,
) -> (f64, f64) {
    let n_samples = 21usize;
    let mut samples: Vec<(f64, f64)> = Vec::with_capacity(n_samples);
    let mut max_y = f64::NEG_INFINITY;
    let mut min_y = f64::INFINITY;
    for i in 0..n_samples {
        let sz = 0.53 + 0.13 * (i as f64) / ((n_samples - 1) as f64);
        let z = frame.z_min + frame.height * sz;
        let (hit, _) = project_front_surface_y(head, ex, z, y_start, z_floor, fallback_lid_y);
        if (hit.y - fallback_lid_y).abs() > 1e-9 {
            samples.push((z, hit.y));
            max_y = max_y.max(hit.y);
            min_y = min_y.min(hit.y);
        }
    }
    if samples.len() < 5 || (max_y - min_y) < frame.depth * 0.025 {
        return (fallback_z, fallback_lid_y);
    }
    let thresh = min_y + 0.55 * (max_y - min_y);
    let mut z_sum = 0.0;
    let mut w_sum = 0.0;
    for &(z, y) in &samples {
        if y >= thresh {
            let w = (y - min_y).max(1e-6);
            z_sum += z * w;
            w_sum += w;
        }
    }
    let socket_z = if w_sum > 1e-9 { z_sum / w_sum } else { fallback_z };
    let (upper_lid, _) = project_front_surface_y(
        head,
        ex,
        socket_z + frame.height * 0.026,
        y_start,
        z_floor,
        min_y,
    );
    (socket_z, upper_lid.y)
}

pub fn make_head_eyes(head: &PolyMesh, op_id: u32) -> Result<PolyMesh, String> {
    if head.verts.is_empty() {
        return Err("head_eyes requires non-empty head mesh".into());
    }
    let frame = crate::core::primitives::head_zones::HeadZoneFrame::from_mesh(head);
    let scale = (frame.height / 0.284).max(0.1);
    let eye_r = 0.0118 * scale;
    let eye_x = frame.half_w * 0.340;
    let fallback_y = frame.y_front + frame.depth * 0.186;
    let fallback_z = frame.z_min + frame.height * 0.625;

    let mut out = PolyMesh::new();
    out.materials.push(crate::mesh::Material {
        name: "eye_sclera".into(),
        color: [0.98, 0.97, 0.96, 1.0],
        metallic: 0.0,
        roughness: 0.10,
        ..crate::mesh::Material::default()
    });
    out.materials.push(crate::mesh::Material {
        name: "eye_iris".into(),
        color: [0.96, 0.97, 0.99, 1.0],
        metallic: 0.0,
        roughness: 0.06,
        ..crate::mesh::Material::default()
    });
    out.materials.push(crate::mesh::Material {
        name: "eye_pupil".into(),
        color: [0.95, 0.95, 0.96, 1.0],
        metallic: 0.0,
        roughness: 0.04,
        ..crate::mesh::Material::default()
    });
    out.materials.push(crate::mesh::Material {
        name: "eye_lashes".into(),
        color: [0.10, 0.08, 0.07, 1.0],
        metallic: 0.0,
        roughness: 0.60,
        ..crate::mesh::Material::default()
    });

    let z_floor = frame.z_min - 0.02 * frame.height;
    let y_start = frame.y_front - frame.depth * 0.20;
    let lash_col = [0.08_f32, 0.06, 0.05, 1.0];

    for side in [-1.0_f64, 1.0_f64] {
        let ex = frame.cx + side * eye_x;
        let (socket_z, upper_lid_y) = detect_eye_socket_zy(
            head,
            ex,
            &frame,
            y_start,
            z_floor,
            fallback_z,
            fallback_y - eye_r,
        );
        let adaptive_eye_y = (upper_lid_y + eye_r * 0.98)
            .clamp(frame.y_front + frame.depth * 0.145, frame.y_front + frame.depth * 0.220);
        let center = Vec3::new(ex, adaptive_eye_y, socket_z);
        append_anatomical_eyeball(&mut out, center, eye_r, op_id);

        let n_lash = 16usize;
        let mut lash_pts: Vec<(Vec3, Vec3)> = Vec::with_capacity(n_lash);
        let half_span = eye_r * 1.12;
        for k in 0..n_lash {
            let t = (k as f64) / ((n_lash - 1) as f64);
            let lx = center.x + side * (-half_span + 2.0 * half_span * t);
            let arch = (t * std::f64::consts::PI).sin();
            let lz = socket_z + eye_r * (0.17 + 0.33 * arch);
            let (hit_p, hit_n) =
                project_front_surface_y(head, lx, lz, y_start, z_floor, adaptive_eye_y - eye_r * 0.85);
            let p = Vec3::new(lx, hit_p.y.min(adaptive_eye_y - eye_r * 0.78), lz)
                + hit_n * (0.0004 * scale);
            lash_pts.push((p, hit_n));
        }
        let face_start = out.faces.len();
        add_tapered_brow_arch(&mut out, &lash_pts, 0.00065 * scale, 0.00090 * scale, op_id);

        let upper_fibers = 24usize;
        for fi in 0..upper_fibers {
            let t = (fi as f64 + 0.5) / (upper_fibers as f64);
            let idx_f = t * ((n_lash - 1) as f64);
            let i0 = (idx_f.floor() as usize).min(n_lash - 2);
            let frac = idx_f - i0 as f64;
            let root = lash_pts[i0].0 * (1.0 - frac) + lash_pts[i0 + 1].0 * frac;
            let nrm = (lash_pts[i0].1 * (1.0 - frac) + lash_pts[i0 + 1].1 * frac).normalized();
            let len_profile = 0.58 + 0.42 * (t * std::f64::consts::PI).sin() + 0.20 * t;
            let lash_len = (0.0044 * len_profile) * scale;
            let splay_x = side * (0.10 + 0.42 * t) * lash_len;
            let mut fpts = Vec::with_capacity(5);
            for s in 0..5 {
                let st = (s as f64) / 4.0;
                let fwd = -lash_len * (0.82 * st - 0.14 * st * st);
                let curl_up = lash_len * (0.18 * st + 0.68 * st * st);
                let p = root + Vec3::new(splay_x * st, fwd, curl_up);
                fpts.push((p, nrm));
            }
            add_tapered_fiber(&mut out, &fpts, 0.00034 * scale, op_id);
        }

        let lower_fibers = 10usize;
        for fi in 0..lower_fibers {
            let t = 0.15 + 0.72 * ((fi as f64 + 0.5) / (lower_fibers as f64));
            let lx = center.x + side * (-half_span + 2.0 * half_span * t);
            let dip = (t * std::f64::consts::PI).sin();
            let lz = socket_z - eye_r * (0.16 + 0.18 * dip);
            let (hit_p, hit_n) =
                project_front_surface_y(head, lx, lz, y_start, z_floor, adaptive_eye_y - eye_r * 0.85);
            let root = Vec3::new(lx, hit_p.y.min(adaptive_eye_y - eye_r * 0.76), lz)
                + hit_n * (0.0003 * scale);
            let lash_len = (0.0020 * (0.65 + 0.35 * dip)) * scale;
            let splay_x = side * (0.15 + 0.30 * t) * lash_len;
            let mut fpts = Vec::with_capacity(4);
            for s in 0..4 {
                let st = (s as f64) / 3.0;
                let p = root + Vec3::new(splay_x * st, -lash_len * 0.85 * st, -lash_len * (0.35 * st + 0.30 * st * st));
                fpts.push((p, hit_n));
            }
            add_tapered_fiber(&mut out, &fpts, 0.00022 * scale, op_id);
        }

        for f in &mut out.faces[face_start..] {
            f.mat_id = 3;
            f.colors = vec![lash_col; f.verts.len()];
        }
    }

    out.smooth_angle_deg = Some(85.0);
    out.weighted_normals = true;
    Ok(out)
}

fn smooth_snap_to_surface(
    verts: &[Vec3],
    normals: &[Vec3],
    p: Vec3,
    z_floor: f64,
    scale: f64,
    offset: f64,
) -> (Vec3, Vec3) {
    let eps = (0.008 * scale).max(1e-5);
    let eps2 = eps * eps;
    let k_max = 8usize;
    let mut best: SmallVec<[(f64, usize); 8]> = SmallVec::new();
    for (i, &v) in verts.iter().enumerate() {
        if v.z < z_floor {
            continue;
        }
        let d2 = (v - p).dot(v - p);
        if best.len() < k_max {
            best.push((d2, i));
            best.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        } else if d2 < best[k_max - 1].0 {
            best[k_max - 1] = (d2, i);
            best.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        }
    }
    if best.is_empty() {
        return (p, Vec3::new(0.0, -1.0, 0.0));
    }
    let mut pos = Vec3::ZERO;
    let mut nrm = Vec3::ZERO;
    let mut wsum = 0.0;
    for &(d2, idx) in &best {
        let w = 1.0 / ((d2 + eps2) * (d2 + eps2));
        pos = pos + verts[idx] * w;
        nrm = nrm + normals[idx] * w;
        wsum += w;
    }
    if wsum > 1e-18 {
        pos = pos * (1.0 / wsum);
        nrm = nrm * (1.0 / wsum);
    }
    let nl = nrm.len();
    let unit_n = if nl > 1e-9 {
        nrm * (1.0 / nl)
    } else {
        Vec3::new(0.0, -1.0, 0.0)
    };
    (pos + unit_n * offset, unit_n)
}

fn ray_tri_hit_plus_y(ox: f64, oy: f64, oz: f64, a: Vec3, b: Vec3, c: Vec3) -> Option<f64> {
    let e1 = b - a;
    let e2 = c - a;
    let h = Vec3::new(e2.z, 0.0, -e2.x);
    let det = e1.dot(h);
    if det.abs() < 1e-12 {
        return None;
    }
    let inv_det = 1.0 / det;
    let s = Vec3::new(ox - a.x, oy - a.y, oz - a.z);
    let u = s.dot(h) * inv_det;
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let q = s.cross(e1);
    let v = q.y * inv_det;
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let t = e2.dot(q) * inv_det;
    if t > 1e-6 {
        Some(t)
    } else {
        None
    }
}

fn project_front_surface_y(
    head: &PolyMesh,
    x: f64,
    z: f64,
    y_start: f64,
    z_floor: f64,
    fallback_y: f64,
) -> (Vec3, Vec3) {
    let mut best_t = f64::INFINITY;
    let mut best_n = Vec3::new(0.0, -1.0, 0.0);
    for f in &head.faces {
        let k = f.verts.len();
        if k < 3 {
            continue;
        }
        let a = head.verts[f.verts[0]];
        if a.z < z_floor {
            continue;
        }
        for i in 1..(k - 1) {
            let b = head.verts[f.verts[i]];
            let c = head.verts[f.verts[i + 1]];
            if let Some(t) = ray_tri_hit_plus_y(x, y_start, z, a, b, c) {
                if t < best_t {
                    best_t = t;
                    let mut n = (b - a).cross(c - a);
                    let nl = n.len();
                    if nl > 1e-12 {
                        n = n * (1.0 / nl);
                        if n.y > 0.0 {
                            n = n * -1.0;
                        }
                        best_n = n;
                    }
                }
            }
        }
    }
    if best_t.is_finite() {
        (Vec3::new(x, y_start + best_t, z), best_n)
    } else {
        (Vec3::new(x, fallback_y, z), Vec3::new(0.0, -1.0, 0.0))
    }
}

fn add_tapered_brow_arch(
    out: &mut PolyMesh,
    pts: &[(Vec3, Vec3)],
    max_half_height: f64,
    max_thickness: f64,
    op_id: u32,
) {
    let n = pts.len();
    if n < 3 {
        return;
    }
    let profile_segs = 8usize;
    let mut rings: Vec<Vec<usize>> = Vec::with_capacity(n);

    for i in 0..n {
        let t = (i as f64) / ((n - 1) as f64);
        let head_taper = (t / 0.16).clamp(0.0, 1.0);
        let head_smooth = head_taper * head_taper * (3.0 - 2.0 * head_taper);
        let tail_taper = ((1.0 - t) / 0.42).clamp(0.0, 1.0);
        let tail_smooth = tail_taper * tail_taper * (3.0 - 2.0 * tail_taper);
        let width_scale = (0.32 + 0.68 * head_smooth) * (0.18 + 0.82 * tail_smooth);
        let thick_scale = (0.40 + 0.60 * head_smooth) * (0.28 + 0.72 * tail_smooth);
        let hh = max_half_height * width_scale;
        let th = max_thickness * thick_scale;

        let (pos, nrm) = pts[i];
        let dir_raw = if i == 0 {
            pts[1].0 - pos
        } else if i + 1 < n {
            pts[i + 1].0 - pts[i - 1].0
        } else {
            pos - pts[i - 1].0
        };
        let dl = dir_raw.len();
        let dir = if dl > 1e-9 {
            dir_raw * (1.0 / dl)
        } else {
            Vec3::new(1.0, 0.0, 0.0)
        };
        let up_raw = nrm.cross(dir);
        let ul = up_raw.len();
        let mut up = if ul > 1e-9 {
            up_raw * (1.0 / ul)
        } else {
            Vec3::new(0.0, 0.0, 1.0)
        };
        if up.z < 0.0 {
            up = up * -1.0;
        }

        let mut ring = Vec::with_capacity(profile_segs);
        for j in 0..profile_segs {
            let ang = 2.0 * std::f64::consts::PI * (j as f64) / (profile_segs as f64);
            let (s, c) = ang.sin_cos();
            let front = if s >= 0.0 { s * th } else { s * th * 0.35 };
            let p = pos + up * (c * hh) + nrm * front;
            ring.push(out.add_vert(p));
        }
        rings.push(ring);
    }

    let flip = (pts[1].0 - pts[0].0).x < 0.0;

    for i in 0..(n - 1) {
        for j in 0..profile_segs {
            let nj = (j + 1) % profile_segs;
            if flip {
                out.add_face(
                    smallvec![rings[i][j], rings[i][nj], rings[i + 1][nj], rings[i + 1][j]],
                    op_id,
                    None,
                );
            } else {
                out.add_face(
                    smallvec![rings[i][j], rings[i + 1][j], rings[i + 1][nj], rings[i][nj]],
                    op_id,
                    None,
                );
            }
        }
    }

    let c0 = out.add_vert(pts[0].0);
    for j in 0..profile_segs {
        let nj = (j + 1) % profile_segs;
        if flip {
            out.add_face(smallvec![c0, rings[0][nj], rings[0][j]], op_id, None);
        } else {
            out.add_face(smallvec![c0, rings[0][j], rings[0][nj]], op_id, None);
        }
    }
    let last = n - 1;
    let c1 = out.add_vert(pts[last].0);
    for j in 0..profile_segs {
        let nj = (j + 1) % profile_segs;
        if flip {
            out.add_face(smallvec![c1, rings[last][j], rings[last][nj]], op_id, None);
        } else {
            out.add_face(smallvec![c1, rings[last][nj], rings[last][j]], op_id, None);
        }
    }
}

fn add_tapered_fiber(
    out: &mut PolyMesh,
    pts: &[(Vec3, Vec3)],
    root_radius: f64,
    op_id: u32,
) {
    let n = pts.len();
    if n < 2 {
        return;
    }
    let segs = 4usize;
    let mut rings: Vec<[usize; 4]> = Vec::with_capacity(n);
    for i in 0..n {
        let t = (i as f64) / ((n - 1) as f64);
        let (pos, nrm) = pts[i];
        let dir_raw = if i == 0 {
            pts[1].0 - pos
        } else if i + 1 < n {
            pts[i + 1].0 - pts[i - 1].0
        } else {
            pos - pts[i - 1].0
        };
        let dl = dir_raw.len();
        let dir = if dl > 1e-9 {
            dir_raw * (1.0 / dl)
        } else {
            Vec3::new(1.0, 0.0, 0.0)
        };
        let side_raw = dir.cross(nrm);
        let sl = side_raw.len();
        let side = if sl > 1e-9 {
            side_raw * (1.0 / sl)
        } else {
            Vec3::new(0.0, 0.0, 1.0)
        };
        let up_raw = side.cross(dir);
        let ul = up_raw.len();
        let up = if ul > 1e-9 { up_raw * (1.0 / ul) } else { nrm };

        let r = root_radius * (1.0 - 0.88 * t.powf(1.35)).max(root_radius * 0.08);
        let mut ring = [0usize; 4];
        for j in 0..4 {
            let ang = 0.5 * std::f64::consts::PI * (j as f64);
            let p = pos + side * (ang.cos() * r) + up * (ang.sin() * r * 0.78);
            ring[j] = out.add_vert(p);
        }
        rings.push(ring);
    }

    for i in 0..(n - 1) {
        let v0 = (i as f32) / ((n - 1) as f32);
        let v1 = ((i + 1) as f32) / ((n - 1) as f32);
        for j in 0..segs {
            let nj = (j + 1) % segs;
            let u0 = (j as f32) * 0.25;
            let u1 = ((j + 1) as f32) * 0.25;
            let fi = out.faces.len();
            out.add_face(
                smallvec![rings[i][j], rings[i][nj], rings[i + 1][nj], rings[i + 1][j]],
                op_id,
                None,
            );
            out.faces[fi].uvs = vec![[u0, v0], [u1, v0], [u1, v1], [u0, v1]];
        }
    }
    let c0 = out.add_vert(pts[0].0);
    let last = n - 1;
    let tip_d = pts[last].0 - pts[last - 1].0;
    let tl = tip_d.len();
    let c1 = out.add_vert(
        pts[last].0
            + if tl > 1e-9 {
                tip_d * (root_radius * 1.4 / tl)
            } else {
                Vec3::ZERO
            },
    );
    for j in 0..segs {
        let nj = (j + 1) % segs;
        let f0 = out.faces.len();
        out.add_face(smallvec![c0, rings[0][nj], rings[0][j]], op_id, None);
        out.faces[f0].uvs = vec![[0.5, 0.0], [1.0, 0.0], [0.0, 0.0]];
        let f1 = out.faces.len();
        out.add_face(smallvec![c1, rings[last][j], rings[last][nj]], op_id, None);
        out.faces[f1].uvs = vec![[0.5, 1.0], [0.0, 1.0], [1.0, 1.0]];
    }
}

pub fn make_head_brows(head: &PolyMesh, op_id: u32) -> Result<PolyMesh, String> {
    if head.verts.is_empty() {
        return Err("head_brows requires non-empty head mesh".into());
    }
    let vn = compute_vertex_normals(head);
    let frame = crate::core::primitives::head_zones::HeadZoneFrame::from_mesh(head);
    let scale = (frame.height / 0.284).max(0.1);
    let z_floor = frame.z_min - 0.02 * frame.height;
    let y_start = frame.y_front - frame.depth * 0.20;
    let fallback_y = frame.y_front + frame.depth * 0.14;
    let (socket_z, _) = detect_eye_socket_zy(
        head,
        frame.cx + frame.half_w * 0.340,
        &frame,
        y_start,
        z_floor,
        frame.z_min + frame.height * 0.625,
        fallback_y,
    );
    let brow_z = socket_z + frame.height * 0.049;
    let span = frame.half_w * 0.62;

    let mut out = PolyMesh::new();
    for side in [-1.0_f64, 1.0_f64] {
        let n_pts = 18usize;
        let mut raw_hits: Vec<(Vec3, Vec3)> = Vec::with_capacity(n_pts);
        for k in 0..n_pts {
            let t = (k as f64) / ((n_pts - 1) as f64);
            let x = frame.cx + side * (span * (0.14 + 0.86 * t));
            let arch_peak = (-0.5 * ((t - 0.64) / 0.28).powi(2)).exp();
            let tail_drop = ((t - 0.66).max(0.0) / 0.34).powi(2);
            let arch = (0.0046 * arch_peak - 0.0014 * (1.0 - t) - 0.0036 * tail_drop) * scale;
            let z = brow_z + arch;
            let (hit_p, hit_n) =
                project_front_surface_y(head, x, z, y_start, z_floor, fallback_y);
            let (p, n) = if hit_p.y == fallback_y {
                smooth_snap_to_surface(&head.verts, &vn, hit_p, z_floor, scale, 0.0010 * scale)
            } else {
                (hit_p, hit_n)
            };
            raw_hits.push((p, n));
        }

        let mut pts = raw_hits.clone();
        for _ in 0..2 {
            let prev = pts.clone();
            for i in 1..(n_pts - 1) {
                let avg_y = prev[i].0.y * 0.5 + (prev[i - 1].0.y + prev[i + 1].0.y) * 0.25;
                pts[i].0.y = avg_y.min(raw_hits[i].0.y);
                let avg_n = prev[i].1 * 0.5 + (prev[i - 1].1 + prev[i + 1].1) * 0.25;
                let nl = avg_n.len();
                if nl > 1e-9 {
                    pts[i].1 = avg_n * (1.0 / nl);
                }
            }
        }
        let mut base_pts = pts.clone();
        for p in &mut base_pts {
            p.0 = p.0 + p.1 * (0.00025 * scale);
        }
        add_tapered_brow_arch(&mut out, &base_pts, 0.0022 * scale, 0.00085 * scale, op_id);

        let n_hairs = 44usize;
        for hi in 0..n_hairs {
            let t = (hi as f64 + 0.5) / (n_hairs as f64);
            let idx_f = t * ((n_pts - 1) as f64);
            let i0 = (idx_f.floor() as usize).min(n_pts - 2);
            let frac = idx_f - i0 as f64;
            let base_p = pts[i0].0 * (1.0 - frac) + pts[i0 + 1].0 * frac;
            let base_n = (pts[i0].1 * (1.0 - frac) + pts[i0 + 1].1 * frac).normalized();
            let tang = (pts[i0 + 1].0 - pts[i0].0).normalized();
            let mut up = base_n.cross(tang).normalized();
            if up.z < 0.0 {
                up = up * -1.0;
            }

            let row_off = match hi % 3 {
                0 => -0.70,
                1 => 0.05,
                _ => 0.68,
            };
            let seed = ((hi as f64) * 2.37 + side).sin();
            let width_env = (0.35 + 0.65 * (t / 0.16).clamp(0.0, 1.0))
                * (0.20 + 0.80 * ((1.0 - t) / 0.42).clamp(0.0, 1.0));
            let z_off = row_off * 0.0026 * width_env * scale;
            let root = base_p + up * z_off + base_n * (0.00035 * scale);

            let growth_ang = if t < 0.20 {
                1.05 - 2.4 * t
            } else if t < 0.66 {
                0.56 - 0.85 * ((t - 0.20) / 0.46)
            } else {
                0.17 - 0.48 * ((t - 0.66) / 0.34)
            } - 0.22 * row_off
                + 0.08 * seed;

            let hair_len = (0.0062 + 0.0018 * width_env + 0.0009 * seed) * scale;
            let dir_2d = (tang * growth_ang.cos() + up * growth_ang.sin()).normalized();

            let mut hpts = Vec::with_capacity(4);
            for s in 0..4 {
                let st = (s as f64) / 3.0;
                let probe = root + dir_2d * (hair_len * st);
                let (hp, hn) = project_front_surface_y(
                    head,
                    probe.x,
                    probe.z,
                    y_start,
                    z_floor,
                    probe.y,
                );
                let lift = (0.00045 + 0.00105 * (st * std::f64::consts::PI * 0.72).sin()) * scale;
                let final_p = Vec3::new(probe.x, hp.y.min(probe.y), probe.z) + hn * lift;
                hpts.push((final_p, hn));
            }
            add_tapered_fiber(&mut out, &hpts, (0.00052 + 0.00014 * width_env) * scale, op_id);
        }
    }

    out.smooth_angle_deg = Some(120.0);
    out.weighted_normals = true;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::primitives::{make_head_base_mesh, HeadBaseMeshParams};

    #[test]
    fn hair_and_brows_snap_onto_morphed_cc0_head() {
        let p = HeadBaseMeshParams {
            brow_prominence: 1.5,
            smile: 0.9,
            eyes_closed: 1.0,
            chin_square: 1.0,
            subsurf_levels: 0,
            ..HeadBaseMeshParams::default()
        };
        let head = make_head_base_mesh(&p, 1).expect("morphed head");
        let hair = make_head_hair_strands(&head, 0.35, 2).expect("hair strands");
        let short_hair = make_head_hair_cc0_short(&head, 1, 4).expect("cc0 short hair");
        let brows = make_head_brows(&head, 3).expect("brows");
        assert!(hair.faces.len() > 500, "expected layered hair cards");
        assert!(short_hair.faces.len() > 1000, "expected subdivided cc0 hair");
        assert!(brows.faces.len() >= 20, "expected eyebrow strips");
        assert!(hair.verts.iter().all(|v| v.x.is_finite() && v.y.is_finite() && v.z.is_finite()));
        assert!(short_hair.verts.iter().all(|v| v.x.is_finite() && v.y.is_finite() && v.z.is_finite()));
        assert!(brows.verts.iter().all(|v| v.x.is_finite() && v.y.is_finite() && v.z.is_finite()));
    }
}
