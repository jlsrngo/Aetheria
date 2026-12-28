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

pub fn make_head_eyes(head: &PolyMesh, op_id: u32) -> Result<PolyMesh, String> {
    if head.verts.is_empty() {
        return Err("head_eyes requires non-empty head mesh".into());
    }
    let frame = crate::core::primitives::head_zones::HeadZoneFrame::from_mesh(head);
    let scale = (frame.height / 0.284).max(0.1);
    let eye_r = 0.0126 * scale;
    let eye_x = frame.half_w * 0.335;
    let eye_y = frame.y_front + frame.depth * 0.205;
    let eye_z = frame.z_min + frame.height * 0.655;
    let mut out = PolyMesh::new();
    for side in [-1.0_f64, 1.0_f64] {
        let mut s = crate::core::primitives::make_sphere(eye_r, 20, 14, op_id);
        for v in &mut s.verts {
            v.x += frame.cx + side * eye_x;
            v.y += eye_y;
            v.z += eye_z;
        }
        let base = out.verts.len();
        out.verts.extend(s.verts);
        for mut f in s.faces {
            for vi in &mut f.verts {
                *vi += base;
            }
            out.faces.push(f);
        }
    }
    out.smooth_angle_deg = Some(85.0);
    out.weighted_normals = true;
    Ok(out)
}

fn smooth_snap_to_surface(verts: &[Vec3], normals: &[Vec3], p: Vec3, scale: f64, offset: f64) -> (Vec3, Vec3) {
    let eps = (0.008 * scale).max(1e-5);
    let eps2 = eps * eps;
    let k_max = 8usize;
    let mut best: SmallVec<[(f64, usize); 8]> = SmallVec::new();
    for (i, &v) in verts.iter().enumerate() {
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
    let unit_n = if nl > 1e-9 { nrm * (1.0 / nl) } else { Vec3::new(0.0, -1.0, 0.0) };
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

pub fn make_head_brows(head: &PolyMesh, op_id: u32) -> Result<PolyMesh, String> {
    if head.verts.is_empty() {
        return Err("head_brows requires non-empty head mesh".into());
    }
    let vn = compute_vertex_normals(head);
    let frame = crate::core::primitives::head_zones::HeadZoneFrame::from_mesh(head);
    let scale = (frame.height / 0.284).max(0.1);
    let brow_z = frame.z_min + frame.height * 0.678;
    let y_start = frame.y_front - frame.depth * 0.20;
    let fallback_y = frame.y_front + frame.depth * 0.14;
    let span = frame.half_w * 0.64;

    let mut out = PolyMesh::new();
    for side in [-1.0_f64, 1.0_f64] {
        let n_pts = 14usize;
        let mut raw_hits: Vec<(Vec3, Vec3)> = Vec::with_capacity(n_pts);
        for k in 0..n_pts {
            let t = (k as f64) / ((n_pts - 1) as f64);
            let x = frame.cx + side * (span * (0.14 + 0.86 * t));
            let arch = ((t * std::f64::consts::PI).sin() * 0.0040 - 0.0010 * (1.0 - t) - 0.0016 * t) * scale;
            let z = brow_z + arch;
            let (hit_p, hit_n) = project_front_surface_y(head, x, z, y_start, fallback_y);
            let (p, n) = if hit_p.y == fallback_y {
                smooth_snap_to_surface(&head.verts, &vn, hit_p, scale, 0.0018 * scale)
            } else {
                (hit_p, hit_n)
            };
            raw_hits.push((p, n));
        }

        let mut pts = raw_hits.clone();
        for i in 1..(n_pts - 1) {
            let avg_y = raw_hits[i].0.y * 0.5 + (raw_hits[i - 1].0.y + raw_hits[i + 1].0.y) * 0.25;
            pts[i].0.y = avg_y.min(raw_hits[i].0.y);
            let avg_n = raw_hits[i].1 * 0.5 + (raw_hits[i - 1].1 + raw_hits[i + 1].1) * 0.25;
            let nl = avg_n.len();
            if nl > 1e-9 {
                pts[i].1 = avg_n * (1.0 / nl);
            }
        }
        for p in &mut pts {
            p.0 = p.0 + p.1 * (0.0012 * scale);
        }
        add_ribbon(&mut out, &pts, 0.0056 * scale, 0.0020 * scale, 0.0026 * scale, op_id);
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
