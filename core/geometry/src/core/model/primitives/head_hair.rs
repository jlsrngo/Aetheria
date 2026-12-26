use crate::math::Vec3;
use crate::mesh::PolyMesh;
use smallvec::smallvec;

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

pub fn make_head_brows(head: &PolyMesh, op_id: u32) -> Result<PolyMesh, String> {
    if head.verts.is_empty() {
        return Err("head_brows requires non-empty head mesh".into());
    }
    let vn = compute_vertex_normals(head);
    let aabb = head.aabb();
    let cx = 0.5 * (aabb.min.x + aabb.max.x);
    let h = aabb.max.z - aabb.min.z;
    let brow_z = aabb.min.z + h * 0.675;
    let y_front = aabb.min.y + 0.14 * (aabb.max.y - aabb.min.y);
    let span = 0.28 * (aabb.max.x - aabb.min.x).min(0.22);

    let mut out = PolyMesh::new();
    for side in [-1.0_f64, 1.0_f64] {
        let mut pts = Vec::with_capacity(6);
        for k in 0..6 {
            let t = (k as f64) / 5.0;
            let x = cx + side * (span * (0.28 + 0.78 * t));
            let arch = (t * std::f64::consts::PI).sin() * 0.0032 - t * 0.0012;
            let raw = Vec3::new(x, y_front, brow_z + arch);
            let (snapped, nrm) = snap_to_surface(head, &head.verts, &vn, raw, 0.0020);
            pts.push((snapped, nrm));
        }
        add_ribbon(&mut out, &pts, 0.0034, 0.0014, 0.0022, op_id);
    }

    out.smooth_angle_deg = Some(75.0);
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
        let brows = make_head_brows(&head, 3).expect("brows");
        assert!(hair.faces.len() > 500, "expected layered hair cards");
        assert!(brows.faces.len() >= 20, "expected eyebrow strips");
        assert!(hair.verts.iter().all(|v| v.x.is_finite() && v.y.is_finite() && v.z.is_finite()));
        assert!(brows.verts.iter().all(|v| v.x.is_finite() && v.y.is_finite() && v.z.is_finite()));
    }
}
