use super::*;

pub(crate) fn sculpt_pose_displacements(
    verts: &[Vec3],
    faces: &[crate::core::mesh::Face],
    normals: &[Vec3],
    affected: &[usize],
    in_affected: &[bool],
    adj: &[Vec<usize>],
    center: Vec3,
    radius: f64,
    strength: f64,
    dir: Vec3,
    falloff: SculptFalloff,
    hardness: f64,
    pose_mode: SculptPoseMode,
    pose_target: Option<Vec3>,
    pose_origin: SculptPoseOrigin,
) -> Vec<(usize, Vec3)> {
    let mut sum_n = Vec3::ZERO;
    let mut root_vi: Option<(usize, f64)> = None;
    for &i in affected {
        let d = (verts[i] - center).len();
        if d < radius {
            sum_n = sum_n + normals[i] * falloff.evaluate_hardness(d, radius, hardness);
            if root_vi.is_none_or(|(_, bd)| d < bd) {
                root_vi = Some((i, d));
            }
        }
    }
    let avg_axis = if sum_n.len_sq() > 1e-12 { sum_n.normalized() } else { Vec3::Z };
    let limb = if dir.len_sq() > 1e-12 { dir.normalized() } else { Vec3::X };
    let bend_axis = limb.cross(avg_axis);
    let axis = if bend_axis.len_sq() > 1e-12 { bend_axis.normalized() } else { avg_axis };
    let max_angle = strength.clamp(-1.5, 1.5);
    let nv = verts.len();
    let mut geo_dist = vec![f64::INFINITY; nv];
    if let Some((start_vi, _)) = root_vi {
        let mut q = std::collections::VecDeque::new();
        geo_dist[start_vi] = 0.0;
        q.push_back(start_vi);
        while let Some(u) = q.pop_front() {
            let du = geo_dist[u];
            for &w in &adj[u] {
                if !in_affected[w] {
                    continue;
                }
                let nd = du + (verts[w] - verts[u]).len();
                if nd <= radius * 1.5 && nd < geo_dist[w] {
                    geo_dist[w] = nd;
                    q.push_back(w);
                }
            }
        }
    }
    let seg_len = radius * 0.33;
    let g_of = |i: usize, p: Vec3| -> f64 {
        let limb_proj = (p - center).dot(limb);
        if limb_proj <= radius * 0.05 {
            0.0
        } else if geo_dist[i].is_finite() {
            geo_dist[i].min(limb_proj.max(0.0))
        } else {
            (p - center).len()
        }
    };
    let (nseg, mut pivots, vert_tier_map) = if pose_origin != SculptPoseOrigin::Topology && !faces.is_empty() {
        let mut seed_fs = 0u32;
        let mut best_fs_d = f64::INFINITY;
        for f in faces {
            if f.verts.is_empty() {
                continue;
            }
            let c = f.verts.iter().fold(Vec3::ZERO, |acc, &vi| acc + verts[vi])
                * (1.0 / f.verts.len() as f64);
            let d = (c - center).len();
            if d < best_fs_d {
                best_fs_d = d;
                seed_fs = f.face_set;
            }
        }
        let mut vert_fs: Vec<u32> = vec![seed_fs; nv];
        let mut fs_order: Vec<u32> = vec![seed_fs];
        for &i in affected {
            if (verts[i] - center).len() >= radius {
                continue;
            }
            for f in faces {
                if f.verts.contains(&i) {
                    vert_fs[i] = f.face_set;
                    if !fs_order.contains(&f.face_set) {
                        fs_order.push(f.face_set);
                    }
                    break;
                }
            }
        }
        if fs_order.len() > 1 {
            fs_order[1..].sort_by(|a, b| {
                let ca = affected
                    .iter()
                    .filter(|&&i| vert_fs[i] == *a && (verts[i] - center).len() < radius)
                    .map(|&i| g_of(i, verts[i]))
                    .fold(0.0f64, |acc, x| acc + x)
                    / affected
                        .iter()
                        .filter(|&&i| vert_fs[i] == *a && (verts[i] - center).len() < radius)
                        .count()
                        .max(1) as f64;
                let cb = affected
                    .iter()
                    .filter(|&&i| vert_fs[i] == *b && (verts[i] - center).len() < radius)
                    .map(|&i| g_of(i, verts[i]))
                    .fold(0.0f64, |acc, x| acc + x)
                    / affected
                        .iter()
                        .filter(|&&i| vert_fs[i] == *b && (verts[i] - center).len() < radius)
                        .count()
                        .max(1) as f64;
                ca.total_cmp(&cb)
            });
            let nseg = if pose_origin == SculptPoseOrigin::FaceSetsFk {
                fs_order.len().clamp(1, 16)
            } else {
                1
            };
            let mut pivs = vec![center; nseg];
            for (k, &fs_id) in fs_order.iter().take(nseg).enumerate() {
                if k == 0 {
                    pivs[k] = center;
                } else {
                    let mut sum = Vec3::ZERO;
                    let mut cnt = 0usize;
                    for &i in affected {
                        if vert_fs[i] == fs_id && (verts[i] - center).len() < radius {
                            sum = sum + verts[i];
                            cnt += 1;
                        }
                    }
                    pivs[k] = if cnt > 0 { sum * (1.0 / cnt as f64) } else { center };
                }
            }
            let mut vtier = vec![0usize; nv];
            if pose_origin == SculptPoseOrigin::FaceSetsFk {
                for &i in affected {
                    if let Some(pos) = fs_order.iter().position(|&id| id == vert_fs[i]) {
                        vtier[i] = pos.min(nseg - 1);
                    }
                }
            }
            (nseg, pivs, Some(vtier))
        } else {
            let max_g = affected
                .iter()
                .map(|&i| g_of(i, verts[i]))
                .fold(0.0f64, f64::max);
            let nseg = ((max_g / seg_len).floor() as usize + 1).clamp(1, 16);
            let mut pivs = vec![center; nseg];
            let mut counts = vec![0usize; nseg];
            let mut sums = vec![Vec3::ZERO; nseg];
            for &i in affected {
                if (verts[i] - center).len() >= radius {
                    continue;
                }
                let tier = ((g_of(i, verts[i]) / seg_len) as usize).min(nseg - 1);
                sums[tier] = sums[tier] + verts[i];
                counts[tier] += 1;
            }
            for k in 0..nseg {
                if counts[k] > 0 {
                    pivs[k] = sums[k] * (1.0 / counts[k] as f64);
                } else if k > 0 {
                    pivs[k] = pivs[k - 1] + limb * seg_len;
                }
            }
            pivs[0] = center;
            (nseg, pivs, None)
        }
    } else {
        let max_g = affected
            .iter()
            .map(|&i| g_of(i, verts[i]))
            .fold(0.0f64, f64::max);
        let nseg = ((max_g / seg_len).floor() as usize + 1).clamp(1, 16);
        let mut pivs = vec![center; nseg];
        let mut counts = vec![0usize; nseg];
        let mut sums = vec![Vec3::ZERO; nseg];
        for &i in affected {
            if (verts[i] - center).len() >= radius {
                continue;
            }
            let tier = ((g_of(i, verts[i]) / seg_len) as usize).min(nseg - 1);
            sums[tier] = sums[tier] + verts[i];
            counts[tier] += 1;
        }
        for k in 0..nseg {
            if counts[k] > 0 {
                pivs[k] = sums[k] * (1.0 / counts[k] as f64);
            } else if k > 0 {
                pivs[k] = pivs[k - 1] + limb * seg_len;
            }
        }
        pivs[0] = center;
        (nseg, pivs, None)
    };
    pivots[0] = center;
    let tier_of = |i: usize| -> usize {
        if let Some(ref vt) = vert_tier_map {
            vt[i].min(nseg - 1)
        } else {
            ((g_of(i, verts[i]) / seg_len) as usize).min(nseg - 1)
        }
    };
    let rotate_about = |p: Vec3, piv: Vec3, ax: Vec3, ang: f64| -> Vec3 {
        let rel = p - piv;
        let (s, c) = ang.sin_cos();
        piv + rel * c + ax.cross(rel) * s + ax * (rel.dot(ax) * (1.0 - c))
    };
    let mut updates = Vec::new();
    match pose_mode {
        SculptPoseMode::RotateTwist => {
            if let Some(target) = pose_target {
                let q_mul = |a: [f64; 4], b: [f64; 4]| -> [f64; 4] {
                    [
                        a[0] * b[0] - a[1] * b[1] - a[2] * b[2] - a[3] * b[3],
                        a[0] * b[1] + a[1] * b[0] + a[2] * b[3] - a[3] * b[2],
                        a[0] * b[2] - a[1] * b[3] + a[2] * b[0] + a[3] * b[1],
                        a[0] * b[3] + a[1] * b[2] - a[2] * b[1] + a[3] * b[0],
                    ]
                };
                let q_axis_angle = |ax: Vec3, ang: f64| -> [f64; 4] {
                    let (s, c) = (ang * 0.5).sin_cos();
                    [c, ax.x * s, ax.y * s, ax.z * s]
                };
                let q_rotate = |q: [f64; 4], v: Vec3| -> Vec3 {
                    let u = Vec3::new(q[1], q[2], q[3]);
                    let t = u.cross(v) * 2.0;
                    v + t * q[0] + u.cross(t)
                };
                let q_pow = |q: [f64; 4], w: f64| -> [f64; 4] {
                    let sin_h = (q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
                    if sin_h < 1e-12 {
                        return [1.0, 0.0, 0.0, 0.0];
                    }
                    let half = sin_h.atan2(q[0]);
                    let ax = Vec3::new(q[1] / sin_h, q[2] / sin_h, q[3] / sin_h);
                    q_axis_angle(ax, 2.0 * half * w)
                };
                let mut seg_q: Vec<[f64; 4]> = vec![[1.0, 0.0, 0.0, 0.0]; nseg];
                let tip_rest = affected
                    .iter()
                    .filter(|&&i| (verts[i] - center).len() < radius)
                    .max_by(|&&ia, &&ib| g_of(ia, verts[ia]).total_cmp(&g_of(ib, verts[ib])))
                    .map(|&i| verts[i])
                    .unwrap_or(*pivots.last().unwrap_or(&center));
                let eval_fk = |p_rest: Vec3, tier: usize, sq: &[[f64; 4]]| -> Vec3 {
                    let mut p = p_rest;
                    for k in (0..=tier).rev() {
                        p = pivots[k] + q_rotate(sq[k], p - pivots[k]);
                    }
                    p
                };
                for _iter in 0..8 {
                    for k in (0..nseg).rev() {
                        let piv_cur = if k == 0 {
                            pivots[0]
                        } else {
                            eval_fk(pivots[k], k - 1, &seg_q)
                        };
                        let tip_cur = eval_fk(tip_rest, nseg - 1, &seg_q);
                        let to_tip = tip_cur - piv_cur;
                        let to_tgt = target - piv_cur;
                        let lt = to_tip.len();
                        let lg = to_tgt.len();
                        if lt < 1e-9 || lg < 1e-9 {
                            continue;
                        }
                        let u = to_tip * (1.0 / lt);
                        let v = to_tgt * (1.0 / lg);
                        let c = u.cross(v);
                        let cl = c.len();
                        if cl < 1e-12 {
                            continue;
                        }
                        let rot_ax = c * (1.0 / cl);
                        let ang = u.dot(v).clamp(-1.0, 1.0).acos().min(0.6);
                        let mut parent_q = [1.0, 0.0, 0.0, 0.0];
                        for &sq in &seg_q[..k] {
                            parent_q = q_mul(parent_q, sq);
                        }
                        let parent_inv = [parent_q[0], -parent_q[1], -parent_q[2], -parent_q[3]];
                        let local_ax = q_rotate(parent_inv, rot_ax);
                        seg_q[k] = q_mul(q_axis_angle(local_ax, ang), seg_q[k]);
                    }
                }
                for &i in affected {
                    let d = (verts[i] - center).len();
                    if d < radius {
                        let w = falloff.evaluate_hardness(d, radius, hardness);
                        let tier = tier_of(i);
                        let mut pos = verts[i];
                        for k in (0..=tier).rev() {
                            let qk = q_pow(seg_q[k], w);
                            pos = pivots[k] + q_rotate(qk, pos - pivots[k]);
                        }
                        updates.push((i, pos - verts[i]));
                    }
                }
            } else {
                let seg_share = 1.0 / nseg as f64;
                for &i in affected {
                    let d = (verts[i] - center).len();
                    if d < radius {
                        let w = falloff.evaluate_hardness(d, radius, hardness);
                        let ang = max_angle * w;
                        let tier = tier_of(i);
                        let mut pos = verts[i];
                        for &piv in &pivots[..=tier] {
                            pos = rotate_about(pos, piv, axis, ang * seg_share);
                        }
                        updates.push((i, pos - verts[i]));
                    }
                }
            }
        }
        SculptPoseMode::ScaleTranslate => {
            let s_fac = 1.0 + max_angle * 0.5;
            for &i in affected {
                let d = (verts[i] - center).len();
                if d < radius {
                    let w = falloff.evaluate_hardness(d, radius, hardness);
                    let rel = verts[i] - center;
                    let np = center + rel * (1.0 + (s_fac - 1.0) * w) + limb * (max_angle * radius * 0.25 * w);
                    updates.push((i, np - verts[i]));
                }
            }
        }
        SculptPoseMode::SquashStretch => {
            let stretch = (1.0 + max_angle * 0.5).max(0.2);
            let squash = 1.0 / stretch.sqrt();
            for &i in affected {
                let d = (verts[i] - center).len();
                if d < radius {
                    let w = falloff.evaluate_hardness(d, radius, hardness);
                    let rel = verts[i] - center;
                    let along = limb * rel.dot(limb);
                    let perp = rel - along;
                    let s_a = 1.0 + (stretch - 1.0) * w;
                    let s_p = 1.0 + (squash - 1.0) * w;
                    let np = center + along * s_a + perp * s_p;
                    updates.push((i, np - verts[i]));
                }
            }
        }
    }
    updates
}

fn sculpt_trim_boolean(
    mesh: &PolyMesh,
    center: Vec3,
    plane_n: Vec3,
    radius: f64,
    trim_mode: SculptTrimMode,
    trim_depth: f64,
    op_id: u32,
) -> PolyMesh {
    let n = if plane_n.len_sq() > 1e-12 {
        plane_n.normalized()
    } else {
        Vec3::Z
    };
    let max_ahead = mesh
        .verts
        .iter()
        .map(|p| (*p - center).dot(n))
        .fold(0.0f64, f64::max);
    let depth = if trim_depth.is_finite() && trim_depth > 1e-6 {
        trim_depth
    } else {
        (max_ahead + radius.max(0.25) + 0.1).max(0.1)
    };
    let helper = if n.z.abs() < 0.9 { Vec3::Z } else { Vec3::X };
    let u = helper.cross(n).normalized();
    let v = n.cross(u).normalized();
    let mut cutter = PolyMesh::new();
    let segs = 24usize;
    let r_poly = radius / (std::f64::consts::PI / segs as f64).cos();
    let mut bot_ring = Vec::with_capacity(segs);
    let mut top_ring = Vec::with_capacity(segs);
    for k in 0..segs {
        let th = std::f64::consts::TAU * (k as f64) / (segs as f64);
        let radial = u * (r_poly * th.cos()) + v * (r_poly * th.sin());
        bot_ring.push(cutter.add_vert(center + radial));
    }
    for k in 0..segs {
        let th = std::f64::consts::TAU * (k as f64) / (segs as f64);
        let radial = u * (r_poly * th.cos()) + v * (r_poly * th.sin());
        top_ring.push(cutter.add_vert(center + radial + n * depth));
    }
    let bot_rev: Vec<usize> = bot_ring.iter().copied().rev().collect();
    cutter.add_face(bot_rev, op_id, None);
    cutter.add_face(top_ring.clone(), op_id, None);
    for k in 0..segs {
        let kn = (k + 1) % segs;
        cutter.add_face(vec![bot_ring[k], bot_ring[kn], top_ring[kn], top_ring[k]], op_id, None);
    }

    if trim_mode == SculptTrimMode::Join {
        let mut out = mesh.clone();
        out.append_mesh(&cutter);
        return out;
    }
    let op = match trim_mode {
        SculptTrimMode::Difference => crate::core::csg::boolean::BoolOp::Difference,
        SculptTrimMode::Union => crate::core::csg::boolean::BoolOp::Union,
        SculptTrimMode::Join => unreachable!(),
    };
    let opts = crate::core::csg::boolean::BoolOptions {
        solver: crate::core::csg::boolean::BoolSolver::Auto,
        hole_tolerant: true,
        ..Default::default()
    };
    match crate::core::csg::boolean::boolean_op_opts(mesh, &cutter, op, None, op_id, opts) {
        Ok(res) if !res.faces.is_empty() => res,
        _ => {
            if trim_mode == SculptTrimMode::Difference {
                trim_mesh_plane(mesh, center, n, radius, op_id)
            } else {
                let mut out = mesh.clone();
                out.append_mesh(&cutter);
                out
            }
        }
    }
}

fn sync_sculpt_active_color_layer(out: &mut PolyMesh) {
    if let Some(ref active) = out.active_color_layer.clone() {
        let rows: Vec<Vec<[f32; 4]>> = out.faces.iter().map(|f| f.colors.clone()).collect();
        out.color_layers.insert(active.clone(), rows);
    }
}

fn sculpt_paint_colors(
    out: &mut PolyMesh,
    in_affected: &[bool],
    center: Vec3,
    radius: f64,
    strength: f64,
    falloff: SculptFalloff,
    hardness: f64,
    color: [f32; 4],
) {
    let nv = out.verts.len();
    let eff_color = if strength < 0.0 {
        [1.0 - color[0], 1.0 - color[1], 1.0 - color[2], color[3]]
    } else {
        color
    };
    let s = strength.abs().clamp(0.0, 1.0);
    let mut vw = vec![0.0f32; nv];
    for i in 0..nv {
        if !in_affected[i] {
            continue;
        }
        let d = (out.verts[i] - center).len();
        if d < radius {
            vw[i] = (falloff.evaluate_hardness(d, radius, hardness) * s).clamp(0.0, 1.0) as f32;
        }
    }
    for face in &mut out.faces {
        if face.colors.len() != face.verts.len() {
            face.colors = vec![[1.0, 1.0, 1.0, 1.0]; face.verts.len()];
        }
        for (ci, &vi) in face.verts.iter().enumerate() {
            if vi < nv && vw[vi] > 0.0 {
                let t = vw[vi];
                for ch in 0..4 {
                    face.colors[ci][ch] = face.colors[ci][ch] + (eff_color[ch] - face.colors[ci][ch]) * t;
                }
            }
        }
    }
    sync_sculpt_active_color_layer(out);
}

fn sculpt_color_blur_smear(
    out: &mut PolyMesh,
    in_affected: &[bool],
    center: Vec3,
    radius: f64,
    strength: f64,
    dir: Vec3,
    falloff: SculptFalloff,
    hardness: f64,
    smear: bool,
) {
    let nv = out.verts.len();
    let sign = if strength < 0.0 { -1.0 } else { 1.0 };
    let s = strength.abs().clamp(0.0, 1.0);
    let mut vcol = vec![[0.0f64; 4]; nv];
    let mut vcnt = vec![0.0f64; nv];
    for face in &out.faces {
        let has_cols = face.colors.len() == face.verts.len();
        for (ci, &vi) in face.verts.iter().enumerate() {
            if vi < nv {
                let c = if has_cols {
                    face.colors[ci]
                } else {
                    [1.0, 1.0, 1.0, 1.0]
                };
                for ch in 0..4 {
                    vcol[vi][ch] += c[ch] as f64;
                }
                vcnt[vi] += 1.0;
            }
        }
    }
    for i in 0..nv {
        if vcnt[i] > 0.0 {
            for ch in 0..4 {
                vcol[i][ch] /= vcnt[i];
            }
        } else {
            vcol[i] = [1.0, 1.0, 1.0, 1.0];
        }
    }
    let adj = sculpt_adjacency(out);
    let stroke = (if dir.len_sq() > 1e-12 { dir.normalized() } else { Vec3::X }) * sign;
    let mut next_col = vcol.clone();
    for i in 0..nv {
        if !in_affected[i] || adj[i].is_empty() {
            continue;
        }
        let d = (out.verts[i] - center).len();
        if d >= radius {
            continue;
        }
        let w = falloff.evaluate_hardness(d, radius, hardness);
        let mut avg = [0.0f64; 4];
        let mut wsum = 0.0f64;
        for &nb in &adj[i] {
            let wt = if smear {
                let diff = out.verts[i] - out.verts[nb];
                let edge = if diff.len_sq() > 1e-24 { diff.normalized() } else { Vec3::ZERO };
                edge.dot(stroke).max(0.05)
            } else {
                1.0
            };
            wsum += wt;
            for ch in 0..4 {
                avg[ch] += vcol[nb][ch] * wt;
            }
        }
        if wsum > 1e-12 {
            let t = s * w;
            for ch in 0..4 {
                let target = avg[ch] / wsum;
                next_col[i][ch] = (vcol[i][ch] + (target - vcol[i][ch]) * t).clamp(0.0, 1.0);
            }
        }
    }
    for face in &mut out.faces {
        if face.colors.len() != face.verts.len() {
            face.colors = vec![[1.0, 1.0, 1.0, 1.0]; face.verts.len()];
        }
        for (ci, &vi) in face.verts.iter().enumerate() {
            if vi < nv && in_affected[vi] && (out.verts[vi] - center).len() < radius {
                for ch in 0..4 {
                    face.colors[ci][ch] = next_col[vi][ch] as f32;
                }
            }
        }
    }
    sync_sculpt_active_color_layer(out);
}

pub(crate) fn sculpt_ray_hit_mesh(target: &PolyMesh, origin: Vec3, dir: Vec3) -> Option<(f64, Vec3)> {
    let mut best: Option<(f64, Vec3)> = None;
    for face in &target.faces {
        let m = face.verts.len();
        if m < 3 {
            continue;
        }
        for k in 1..m - 1 {
            let (a, b, c) = (
                target.verts[face.verts[0]],
                target.verts[face.verts[k]],
                target.verts[face.verts[k + 1]],
            );
            let e1 = b - a;
            let e2 = c - a;
            let pvec = dir.cross(e2);
            let det = e1.dot(pvec);
            if det.abs() < 1e-15 {
                continue;
            }
            let inv = 1.0 / det;
            let tvec = origin - a;
            let u = tvec.dot(pvec) * inv;
            if !(0.0..=1.0).contains(&u) {
                continue;
            }
            let qvec = tvec.cross(e1);
            let v = dir.dot(qvec) * inv;
            if v < 0.0 || u + v > 1.0 {
                continue;
            }
            let t = e2.dot(qvec) * inv;
            if t >= 0.0 && t.is_finite() && best.as_ref().is_none_or(|(bd, _)| t < *bd) {
                best = Some((t, origin + dir * t));
            }
        }
    }
    best
}

pub(crate) fn deform_sculpt_inner(
    mesh: &PolyMesh,
    mode: SculptMode,
    center: Vec3,
    radius: f64,
    strength: f64,
    dir: Vec3,
    subdivs: usize,
    params: &SculptParams<'_>,
    op_id: u32,
) -> Result<PolyMesh, String> {
    let falloff = params.falloff;
    let boundary_deform = params.boundary_deform;
    let elastic_deform = params.elastic_deform;
    let pose_mode = params.pose_mode;
    let pose_target = params.pose_target;
    if mesh.faces.is_empty() || mesh.verts.is_empty() {
        return Err("sculpt: empty mesh".into());
    }
    if !radius.is_finite() || radius <= 1e-6 {
        return Err(format!(
            "sculpt: radius must be finite and > 0 (got {radius})"
        ));
    }
    if !strength.is_finite() {
        return Err(format!("sculpt: strength must be finite (got {strength})"));
    }
    let crease_pinch = match params.crease_pinch_factor {
        pf if pf.is_nan() => {
            return Err("[CHECK] sculpt crease_pinch_factor must be finite".into());
        }
        pf if pf < 0.0 || pf > 1.0 => {
            return Err(format!(
                "[CHECK] sculpt crease_pinch_factor {pf} must be within 0..=1 (0 selects the Blender default 0.5)"
            ));
        }
        pf if pf == 0.0 => 0.5,
        pf => pf,
    };
    let mut out = if subdivs > 0 {
        crate::ops::subsurf_catmull_clark(mesh, subdivs, op_id)
    } else {
        mesh.clone()
    };

    let normals = compute_area_weighted_vertex_normals(&out);
    let query_radius = if mode == SculptMode::SnakeHook
        || (matches!(mode, SculptMode::Cloth | SculptMode::ClothFold)
            && resolve_cloth_deform(mode, params.cloth_deform) == SculptClothDeform::SnakeHook)
    {
        radius * 1.5
    } else {
        radius
    };
    let affected = sculpt_affected_indices(&out.verts, center, query_radius);
    let mut in_affected = vec![false; out.verts.len()];
    for &i in &affected {
        in_affected[i] = true;
    }
    match mode {
        SculptMode::Inflate => {
            for (i, v) in out.verts.iter_mut().enumerate() {
                if !in_affected[i] {
                    continue;
                }
                let d = (*v - center).len();
                if d < radius {
                    let w = falloff.evaluate(d, radius);
                    *v = *v + normals[i] * (strength * w);
                }
            }
        }
        SculptMode::Grab => {
            let delta = if dir.len_sq() > 1e-12 { dir.normalized() } else { Vec3::Z };
            for (i, v) in out.verts.iter_mut().enumerate() {
                if !in_affected[i] {
                    continue;
                }
                let d = (*v - center).len();
                if d < radius {
                    let w = falloff.evaluate_hardness(d, radius, params.hardness);
                    *v = *v + delta * (strength * w);
                }
            }
        }
        SculptMode::Pinch => {
            let s = strength.clamp(-0.95, 0.95);
            for (i, v) in out.verts.iter_mut().enumerate() {
                if !in_affected[i] {
                    continue;
                }
                let d = (*v - center).len();
                if d < radius {
                    let w = falloff.evaluate(d, radius);
                    *v = *v + (center - *v) * (s * w);
                }
            }
        }
        SculptMode::Flatten => {
            let plane_n = if dir.len_sq() > 1e-12 {
                dir.normalized()
            } else {
                let mut sum = Vec3::ZERO;
                for (i, v) in out.verts.iter().enumerate() {
                    if !in_affected[i] {
                        continue;
                    }
                    let d = (*v - center).len();
                    if d < radius {
                        sum = sum + normals[i] * falloff.evaluate_hardness(d, radius, params.hardness);
                    }
                }
                if sum.len_sq() > 1e-12 {
                    sum.normalized()
                } else {
                    Vec3::Z
                }
            };
            let s = strength.clamp(-1.0, 1.0);
            for (i, v) in out.verts.iter_mut().enumerate() {
                if !in_affected[i] {
                    continue;
                }
                let d = (*v - center).len();
                if d < radius {
                    let w = falloff.evaluate_hardness(d, radius, params.hardness);
                    let signed = (*v - center).dot(plane_n);
                    if plane_within_bounds(signed, params) {
                        *v = *v - plane_n * (signed * s * w);
                    }
                }
            }
        }
        SculptMode::Crease => {
            for (i, v) in out.verts.iter_mut().enumerate() {
                if !in_affected[i] {
                    continue;
                }
                let d = (*v - center).len();
                if d < radius {
                    let w = falloff.evaluate_hardness(d, radius, params.hardness);
                    let pinch = (center - *v) * (crease_pinch * strength.abs().min(0.85) * w);
                    let indent = normals[i] * (-strength * w);
                    *v = *v + pinch + indent;
                }
            }
        }
        SculptMode::Smooth => {
            if strength < 0.0 {
                let orig = out.verts.clone();
                let adjacency = sculpt_adjacency(&out);
                let s = (-strength).clamp(0.0, 1.0);
                for i in 0..out.verts.len() {
                    if !in_affected[i] || adjacency[i].is_empty() {
                        continue;
                    }
                    let d = (orig[i] - center).len();
                    if d >= radius {
                        continue;
                    }
                    let w = falloff.evaluate_hardness(d, radius, params.hardness);
                    let mut avg = Vec3::ZERO;
                    for &ni in &adjacency[i] {
                        avg = avg + orig[ni];
                    }
                    avg = avg * (1.0 / adjacency[i].len() as f64);
                    out.verts[i] = orig[i] + (orig[i] - avg) * (s * w);
                }
            } else {
                let s = strength.clamp(0.0, 1.0);
                let count = (s * 4.0) as usize;
                let last = 4.0 * (s - count as f64 / 4.0);
                let mut factors: Vec<f64> = vec![1.0; count];
                factors.push(last);
                let adjacency = sculpt_adjacency(&out);
                for f in factors {
                    if f <= 0.0 {
                        continue;
                    }
                    let orig = out.verts.clone();
                    let mut mid = orig.clone();
                    for &i in &affected {
                        if adjacency[i].is_empty() {
                            continue;
                        }
                        let mut avg = Vec3::ZERO;
                        for &ni in &adjacency[i] {
                            avg = avg + orig[ni];
                        }
                        avg = avg * (1.0 / adjacency[i].len() as f64);
                        mid[i] = orig[i] + (avg - orig[i]) * 0.5;
                    }
                    for &i in &affected {
                        if adjacency[i].is_empty() {
                            continue;
                        }
                        let d = (orig[i] - center).len();
                        let w = falloff.evaluate_hardness(d, radius, params.hardness);
                        let mut avg = Vec3::ZERO;
                        for &ni in &adjacency[i] {
                            avg = avg + mid[ni];
                        }
                        avg = avg * (1.0 / adjacency[i].len() as f64);
                        let taubin = mid[i] + (avg - mid[i]) * (-0.53);
                        out.verts[i] = orig[i] + (taubin - orig[i]) * (w * f);
                    }
                }
            }
        }
        SculptMode::ClayStrips => {
            let mut sum_n = Vec3::ZERO;
            for (i, v) in out.verts.iter().enumerate() {
                if !in_affected[i] {
                    continue;
                }
                let d = (*v - center).len();
                if d < radius {
                    sum_n = sum_n + normals[i] * falloff.evaluate(d, radius);
                }
            }
            let plane_n = if sum_n.len_sq() > 1e-12 {
                sum_n.normalized()
            } else {
                Vec3::Z
            };
            let target_h = strength;
            for (i, v) in out.verts.iter_mut().enumerate() {
                if !in_affected[i] {
                    continue;
                }
                let d = (*v - center).len();
                if d < radius {
                    let w = falloff.evaluate(d, radius);
                    let cur_h = (*v - center).dot(plane_n);
                    let delta = (target_h - cur_h) * (0.65 * w);
                    *v = *v + plane_n * delta;
                }
            }
        }
        SculptMode::Layer => {
            let max_h = strength.abs();
            for (i, v) in out.verts.iter_mut().enumerate() {
                if !in_affected[i] {
                    continue;
                }
                let ref_p = params.rest_verts.map(|rv| rv[i]).unwrap_or(*v);
                let d = (ref_p - center).len();
                if d < radius {
                    let w = falloff.evaluate(d, radius);
                    let target_h = (strength * w).clamp(-max_h, max_h);
                    let n_use = params.rest_normals.map(|rn| rn[i]).unwrap_or(normals[i]);
                    if let Some(rv) = params.rest_verts {
                        let cur_h = (*v - rv[i]).dot(n_use);
                        let next_h = if strength >= 0.0 {
                            cur_h.max(target_h)
                        } else {
                            cur_h.min(target_h)
                        };
                        *v = rv[i] + n_use * next_h;
                    } else {
                        *v = *v + n_use * target_h;
                    }
                }
            }
        }
        SculptMode::Cloth | SculptMode::ClothFold => {
            let deform_kind = resolve_cloth_deform(mode, params.cloth_deform);
            let edges = collect_cloth_rest_edges(&out);
            let solved = cloth_deform_solve_stateful(
                &out,
                &normals,
                &in_affected,
                center,
                radius,
                strength,
                dir,
                falloff,
                deform_kind,
                params.cloth_sim_steps,
                params.cloth_damping,
                params.cloth_pin_boundary,
                &edges,
                None,
            );
            out.verts = solved;
        }
        SculptMode::MultiplaneScrape => {
            let mut sum_n = Vec3::ZERO;
            for (i, v) in out.verts.iter().enumerate() {
                if !in_affected[i] {
                    continue;
                }
                let d = (*v - center).len();
                if d < radius {
                    sum_n = sum_n + normals[i] * falloff.evaluate(d, radius);
                }
            }
            let base_n = if sum_n.len_sq() > 1e-12 {
                sum_n.normalized()
            } else {
                Vec3::Z
            };
            let axis = if dir.len_sq() > 1e-12 {
                orthogonal_tangent(base_n, dir)
            } else {
                orthogonal_tangent(base_n, Vec3::Z)
            };
            let side_dir = base_n.cross(axis).normalized();
            let s = strength.abs().clamp(0.0, 1.0);
            let tilt = if params.scrape_angle_deg > 0.0 {
                params.scrape_angle_deg.clamp(1.0, 85.0).to_radians().sin()
            } else {
                0.45
            };
            for (i, v) in out.verts.iter_mut().enumerate() {
                if !in_affected[i] {
                    continue;
                }
                let d = (*v - center).len();
                if d < radius {
                    let w = falloff.evaluate(d, radius);
                    let rel = *v - center;
                    let side = rel.dot(side_dir);
                    let plane_n = (base_n + side_dir * (tilt * side.signum())).normalized();
                    let signed = rel.dot(plane_n);
                    if signed > 0.0 {
                        *v = *v - plane_n * (signed * s * w);
                    }
                }
            }
        }
        SculptMode::SnakeHook => {
            let delta = if dir.len_sq() > 1e-12 { dir.normalized() } else { Vec3::Z };
            let eff_radius = radius * 1.5;
            for (i, v) in out.verts.iter_mut().enumerate() {
                if !in_affected[i] {
                    continue;
                }
                let d = (*v - center).len();
                if d < eff_radius {
                    let w = falloff.evaluate_hardness(d, eff_radius, params.hardness);
                    *v = *v + delta * (strength * w);
                }
            }
        }
        SculptMode::Thumb => {
            let stroke_dir = if dir.len_sq() > 1e-12 {
                dir.normalized()
            } else {
                Vec3::X
            };
            let mut sum_n = Vec3::ZERO;
            for (i, v) in out.verts.iter().enumerate() {
                if !in_affected[i] {
                    continue;
                }
                let d = (*v - center).len();
                if d < radius {
                    sum_n = sum_n + normals[i] * falloff.evaluate(d, radius);
                }
            }
            let avg_n = if sum_n.len_sq() > 1e-12 {
                sum_n.normalized()
            } else {
                Vec3::Z
            };
            let push_dir = avg_n.cross(stroke_dir);
            let push_dir = if push_dir.len_sq() > 1e-12 {
                push_dir.normalized()
            } else {
                Vec3::Y
            };
            for (i, v) in out.verts.iter_mut().enumerate() {
                if !in_affected[i] {
                    continue;
                }
                let d = (*v - center).len();
                if d < radius {
                    let w = falloff.evaluate(d, radius);
                    *v = *v + push_dir * (strength * w);
                }
            }
        }
        SculptMode::Pose => {
            let adj = sculpt_adjacency(&out);
            let updates = sculpt_pose_displacements(
                &out.verts,
                &out.faces,
                &normals,
                &affected,
                &in_affected,
                &adj,
                center,
                radius,
                strength,
                dir,
                falloff,
                params.hardness,
                pose_mode,
                pose_target,
                params.pose_origin,
            );
            for (i, disp) in updates {
                out.verts[i] = out.verts[i] + disp;
            }
        }
        SculptMode::SlideRelax => {
            let orig = out.verts.clone();
            let mut adjacency: Vec<Vec<usize>> = vec![Vec::new(); orig.len()];
            for face in &out.faces {
                let m = face.verts.len();
                for i in 0..m {
                    adjacency[face.verts[i]].push(face.verts[(i + 1) % m]);
                    adjacency[face.verts[(i + 1) % m]].push(face.verts[i]);
                }
            }
            for i in 0..out.verts.len() {
                if !in_affected[i] {
                    continue;
                }
                let d = (orig[i] - center).len();
                if d >= radius || adjacency[i].is_empty() {
                    continue;
                }
                let avg: Vec3 = adjacency[i]
                    .iter()
                    .map(|&ni| orig[ni])
                    .fold(Vec3::ZERO, |a, b| a + b)
                    * (1.0 / adjacency[i].len() as f64);
                let delta = avg - orig[i];
                let tangential = delta - normals[i] * delta.dot(normals[i]);
                let w = falloff.evaluate_hardness(d, radius, params.hardness);
                out.verts[i] = orig[i] + tangential * (strength.clamp(-1.0, 1.0) * w);
            }
        }
        SculptMode::DrawSharp => {
            let s = strength.clamp(-0.95, 0.95);
            for (i, v) in out.verts.iter_mut().enumerate() {
                if !in_affected[i] {
                    continue;
                }
                let d = (*v - center).len();
                if d < radius {
                    let w = falloff.evaluate_hardness(d, radius, params.hardness);
                    let pinch = (center - *v) * (0.35 * s * w);
                    *v = *v + normals[i] * (s * w) + pinch;
                }
            }
        }
        SculptMode::Rotate => {
            let axis = if dir.len_sq() > 1e-12 {
                dir.normalized()
            } else {
                Vec3::Z
            };
            let max_angle = strength.clamp(-1.5, 1.5);
            for (i, v) in out.verts.iter_mut().enumerate() {
                if !in_affected[i] {
                    continue;
                }
                let d = (*v - center).len();
                if d < radius {
                    let w = falloff.evaluate(d, radius);
                    let angle = max_angle * w;
                    let rel = *v - center;
                    let (s, c) = angle.sin_cos();
                    *v =
                        center + rel * c + axis.cross(rel) * s + axis * (rel.dot(axis) * (1.0 - c));
                }
            }
        }
        SculptMode::Boundary => {
            let nv = out.verts.len();
            let orig = out.verts.clone();
            let mut edge_faces: std::collections::BTreeMap<(usize, usize), usize> =
                std::collections::BTreeMap::new();
            let mut adjacency: Vec<Vec<usize>> = vec![Vec::new(); nv];
            for face in &out.faces {
                let m = face.verts.len();
                for i in 0..m {
                    let a = face.verts[i];
                    let b = face.verts[(i + 1) % m];
                    let key = if a < b { (a, b) } else { (b, a) };
                    *edge_faces.entry(key).or_insert(0) += 1;
                    adjacency[a].push(b);
                    adjacency[b].push(a);
                }
            }
            for adj in adjacency.iter_mut() {
                adj.sort_unstable();
                adj.dedup();
            }
            let mut is_boundary = vec![false; nv];
            for ((a, b), count) in &edge_faces {
                if *count == 1 {
                    is_boundary[*a] = true;
                    is_boundary[*b] = true;
                }
            }
            let seed = (0..nv)
                .filter(|&i| in_affected[i])
                .min_by(|&a, &b| {
                    (orig[a] - center)
                        .len_sq()
                        .total_cmp(&(orig[b] - center).len_sq())
                });
            if let Some(seed) = seed {
                let seed_pos = orig[seed];
                let radius_sq = radius * radius;
                let mut steps = vec![usize::MAX; nv];
                let mut queue = std::collections::VecDeque::new();
                steps[seed] = 0;
                queue.push_back(seed);
                let mut closest_boundary: Option<usize> = if is_boundary[seed] {
                    Some(seed)
                } else {
                    None
                };
                while let Some(v) = queue.pop_front() {
                    for &nb in &adjacency[v] {
                        if steps[nb] != usize::MAX {
                            continue;
                        }
                        if (orig[nb] - seed_pos).len_sq() >= radius_sq {
                            continue;
                        }
                        steps[nb] = steps[v] + 1;
                        if is_boundary[nb]
                            && closest_boundary.is_none_or(|cb| steps[nb] < steps[cb])
                        {
                            closest_boundary = Some(nb);
                        }
                        queue.push_back(nb);
                    }
                }
                if let Some(bseed) = closest_boundary {
                    let editable = |v: usize| -> bool {
                        let ncount = adjacency[v].len();
                        let bcount = adjacency[v].iter().filter(|&&nb| is_boundary[nb]).count();
                        ncount > 2 && bcount <= 2
                    };
                    let mut in_ring = vec![false; nv];
                    let mut ring: Vec<usize> = Vec::new();
                    let mut queue = std::collections::VecDeque::new();
                    in_ring[bseed] = true;
                    ring.push(bseed);
                    queue.push_back(bseed);
                    while let Some(v) = queue.pop_front() {
                        if !editable(v) {
                            continue;
                        }
                        for &nb in &adjacency[v] {
                            if is_boundary[nb] && !in_ring[nb] {
                                in_ring[nb] = true;
                                ring.push(nb);
                                queue.push_back(nb);
                            }
                        }
                    }
                    let mut assigned = vec![usize::MAX; nv];
                    let mut queue = std::collections::VecDeque::new();
                    for &rv in &ring {
                        assigned[rv] = rv;
                        queue.push_back(rv);
                    }
                    while let Some(v) = queue.pop_front() {
                        for &nb in &adjacency[v] {
                            if assigned[nb] == usize::MAX && in_affected[nb] {
                                assigned[nb] = assigned[v];
                                queue.push_back(nb);
                            }
                        }
                    }
                    let angle_scale = std::f64::consts::PI * (strength / radius.max(1e-9));
                    if boundary_deform == SculptBoundaryDeform::Bend {
                    for i in 0..nv {
                        let o = assigned[i];
                        if o == usize::MAX || o == i || !in_affected[i] {
                            continue;
                        }
                        let d = (orig[i] - center).len();
                        if d >= radius {
                            continue;
                        }
                        let dir_to_orig = orig[o] - orig[i];
                        if dir_to_orig.len_sq() < 1e-24 {
                            continue;
                        }
                        let axis_raw = dir_to_orig.cross(normals[i]);
                        if axis_raw.len_sq() < 1e-24 {
                            continue;
                        }
                        let axis = axis_raw.normalized();
                        let angle = angle_scale * falloff.evaluate(d, radius);
                        let rel = orig[i] - orig[o];
                        let (s, c) = angle.sin_cos();
                        out.verts[i] = orig[o] + rel * c + axis.cross(rel) * s
                            + axis * (rel.dot(axis) * (1.0 - c));
                    }
                    } else {
                        let mut twist_pivot = Vec3::ZERO;
                        for &rv in &ring {
                            twist_pivot = twist_pivot + orig[rv];
                        }
                        if !ring.is_empty() {
                            twist_pivot = twist_pivot * (1.0 / ring.len() as f64);
                        }
                        let twist_axis_raw = twist_pivot - orig[bseed];
                        let twist_ok = twist_axis_raw.len_sq() > 1e-24;
                        let twist_axis = if twist_ok { twist_axis_raw.normalized() } else { Vec3::Z };
                        let smooth_blend = strength.clamp(0.0, 1.0);
                        for i in 0..nv {
                            let o = assigned[i];
                            if o == usize::MAX || o == i || !in_affected[i] {
                                continue;
                            }
                            let d = (orig[i] - center).len();
                            if d >= radius {
                                continue;
                            }
                            let w = falloff.evaluate(d, radius);
                            if boundary_deform == SculptBoundaryDeform::Twist {
                                if !twist_ok {
                                    continue;
                                }
                                let angle = std::f64::consts::PI * (strength / radius.max(1e-9)) * w;
                                let rel = orig[i] - twist_pivot;
                                let (s, c) = angle.sin_cos();
                                out.verts[i] = twist_pivot + rel * c + twist_axis.cross(rel) * s
                                    + twist_axis * (rel.dot(twist_axis) * (1.0 - c));
                                continue;
                            }
                            let disp = match boundary_deform {
                                SculptBoundaryDeform::Expand => {
                                    let to_pivot = orig[o] - orig[i];
                                    if to_pivot.len_sq() < 1e-24 {
                                        Vec3::ZERO
                                    } else {
                                        to_pivot.normalized() * (strength * w)
                                    }
                                }
                                SculptBoundaryDeform::Inflate => normals[i] * (strength * w),
                                SculptBoundaryDeform::Grab => {
                                    let gdir = if dir.len_sq() > 1e-12 { dir.normalized() } else { Vec3::Z };
                                    gdir * (strength * w)
                                }
                                SculptBoundaryDeform::Smooth => {
                                    let mut avg = Vec3::ZERO;
                                    let mut cnt = 0usize;
                                    for &nb in &adjacency[i] {
                                        avg = avg + orig[nb];
                                        cnt += 1;
                                    }
                                    if cnt == 0 {
                                        Vec3::ZERO
                                    } else {
                                        (avg * (1.0 / cnt as f64) - orig[i]) * (smooth_blend * w)
                                    }
                                }
                                _ => Vec3::ZERO,
                            };
                            out.verts[i] = orig[i] + disp;
                        }
                    }
                }
            }
        }
        SculptMode::Fill => {
            let mut sum_n = Vec3::ZERO;
            for (i, v) in out.verts.iter().enumerate() {
                if !in_affected[i] {
                    continue;
                }
                let d = (*v - center).len();
                if d < radius {
                    sum_n = sum_n + normals[i] * falloff.evaluate(d, radius);
                }
            }
            let plane_n = if sum_n.len_sq() > 1e-12 {
                sum_n.normalized()
            } else {
                Vec3::Z
            };
            for (i, v) in out.verts.iter_mut().enumerate() {
                if !in_affected[i] {
                    continue;
                }
                let d = (*v - center).len();
                if d < radius {
                    let w = falloff.evaluate_hardness(d, radius, params.hardness);
                    let cur_h = (*v - center).dot(plane_n);
                    let delta = strength - cur_h;
                    if delta > 0.0 && plane_within_bounds(cur_h, params) {
                        *v = *v + plane_n * (delta * 0.65 * w);
                    }
                }
            }
        }
        SculptMode::Draw => {
            for (i, v) in out.verts.iter_mut().enumerate() {
                if !in_affected[i] {
                    continue;
                }
                let d = (*v - center).len();
                if d < radius {
                    let w = falloff.evaluate_hardness(d, radius, params.hardness);
                    *v = *v + normals[i] * (strength * w);
                }
            }
        }
        SculptMode::ElasticDeform => {
            let delta = if dir.len_sq() > 1e-12 { dir.normalized() } else { Vec3::Z };
            let nu = 0.4f64;
            let ka = 1.0f64;
            let kb = ka / (4.0 * (1.0 - nu));
            let rs = radius.max(1e-12);
            let kelvin_at = |r: f64, rs_i: f64| -> f64 {
                let re = (r * r + rs_i * rs_i).sqrt();
                (ka - kb) / re + (kb * r * r) / re.powi(3) + (ka * rs_i * rs_i) / (2.0 * re.powi(3))
            };
            let orig = out.verts.clone();
            match elastic_deform {
                SculptElasticDeform::Grab
                | SculptElasticDeform::GrabBiscale
                | SculptElasticDeform::GrabTriscale => {
                    let rs_scaled = [rs, rs * 2.0, rs * 4.0];
                    let kc = 2.0 * (3.0 * ka - 2.0 * kb);
                    let fade = |r: f64| -> f64 {
                        match elastic_deform {
                            SculptElasticDeform::GrabBiscale => {
                                let u = kelvin_at(r, rs_scaled[0]) - kelvin_at(r, rs_scaled[1]);
                                u * kc / (1.0 / rs_scaled[0] - 1.0 / rs_scaled[1])
                            }
                            SculptElasticDeform::GrabTriscale => {
                                let sq = |i: usize| rs_scaled[i] * rs_scaled[i];
                                let w1 = -((sq(2) - sq(0)) / (sq(2) - sq(1)));
                                let w2 = (sq(1) - sq(0)) / (sq(2) - sq(1));
                                let u = kelvin_at(r, rs_scaled[0])
                                    + w1 * kelvin_at(r, rs_scaled[1])
                                    + w2 * kelvin_at(r, rs_scaled[2]);
                                let denom = 1.0 / rs_scaled[0] + w1 / rs_scaled[1] + w2 / rs_scaled[2];
                                u * kc / denom
                            }
                            _ => kelvin_at(r, rs_scaled[0]),
                        }
                    };
                    let f0 = fade(0.0);
                    for i in 0..out.verts.len() {
                        let r = (orig[i] - center).len();
                        let f = if f0 > 0.0 { fade(r) / f0 } else { 0.0 };
                        out.verts[i] = orig[i] + delta * (strength * f);
                    }
                }
                SculptElasticDeform::Scale | SculptElasticDeform::Twist => {
                    let a = 1.0 / (4.0 * std::f64::consts::PI);
                    let b = a / (4.0 * (1.0 - nu));
                    let c = 2.0 * (3.0 * a - 2.0 * b);
                    let brush_normal =
                        sculpt_avg_normal(&orig, &normals, &affected, center, radius, falloff);
                    let field = |p: Vec3| -> Vec3 {
                        let rv = p - center;
                        let re = (rv.len_sq() + rs * rs).sqrt();
                        let re3 = re * re * re;
                        let re5 = re3 * re * re;
                        if elastic_deform == SculptElasticDeform::Scale {
                            let u = (2.0 * b - a) / re3 + (3.0 * rs * rs) / (2.0 * re5);
                            rv * (u * c * strength)
                        } else {
                            let u = -a / re3 + (3.0 * rs * rs) / (2.0 * re5);
                            brush_normal.cross(rv) * (u * c * strength)
                        }
                    };
                    for i in 0..out.verts.len() {
                        let p0 = orig[i];
                        let k1 = field(p0);
                        let k2 = field(p0 + k1 * 0.5);
                        let k3 = field(p0 + k2 * 0.5);
                        let k4 = field(p0 + k3);
                        let disp = (k1 + k2 * 2.0 + k3 * 2.0 + k4) * (1.0 / 6.0);
                        out.verts[i] = p0 + disp;
                    }
                }
            }
        }
        SculptMode::Nudge => {
            let stroke = if dir.len_sq() > 1e-12 { dir.normalized() } else { Vec3::X };
            for (i, v) in out.verts.iter_mut().enumerate() {
                if !in_affected[i] {
                    continue;
                }
                let d = (*v - center).len();
                if d < radius {
                    let w = falloff.evaluate_hardness(d, radius, params.hardness);
                    let tangential = stroke - normals[i] * stroke.dot(normals[i]);
                    *v = *v + tangential * (strength * w);
                }
            }
        }
        SculptMode::Mask => {
            let nv = out.verts.len();
            if out.sculpt_mask.len() != nv {
                out.sculpt_mask.resize(nv, 0.0);
            }
            let amount = strength.clamp(-1.0, 1.0);
            for i in 0..nv {
                if !in_affected[i] {
                    continue;
                }
                let d = (out.verts[i] - center).len();
                if d < radius {
                    let w = (falloff.evaluate(d, radius) * amount) as f32;
                    out.sculpt_mask[i] = (out.sculpt_mask[i] + w).clamp(0.0, 1.0);
                }
            }
        }
        SculptMode::FaceSets => {
            if !out.faces.is_empty() {
                let new_id = out.faces.iter().map(|f| f.face_set).max().unwrap_or(0) + 1;
                let hue = (new_id as f64 * 0.618_033_988_75).fract();
                let (r, g, b) = hsv_to_rgb(hue, 0.75, 0.95);
                for face in &mut out.faces {
                    let centroid = face
                        .verts
                        .iter()
                        .fold(Vec3::ZERO, |acc, &vi| acc + out.verts[vi])
                        * (1.0 / face.verts.len().max(1) as f64);
                    if (centroid - center).len() < radius {
                        face.face_set = new_id;
                        face.colors = vec![[r as f32, g as f32, b as f32, 1.0]; face.verts.len()];
                    }
                }
            }
        }
        SculptMode::Clay => {
            for (i, v) in out.verts.iter_mut().enumerate() {
                if !in_affected[i] {
                    continue;
                }
                let d = (*v - center).len();
                if d < radius {
                    let w = falloff.evaluate(d, radius);
                    let inc = strength * w * w;
                    if let Some(rv) = params.rest_verts {
                        let n_use = params.rest_normals.map(|rn| rn[i]).unwrap_or(normals[i]);
                        let cur_h = (*v - rv[i]).dot(n_use);
                        let cap = strength.abs() * 1.5;
                        let target = if strength >= 0.0 {
                            (cur_h + inc).min(cap)
                        } else {
                            (cur_h + inc).max(-cap)
                        };
                        *v = rv[i] + n_use * target;
                    } else {
                        *v = *v + normals[i] * inc;
                    }
                }
            }
        }
        SculptMode::ClayThumb => {
            let stroke_dir = if dir.len_sq() > 1e-12 {
                dir.normalized()
            } else {
                Vec3::X
            };
            let avg_n = sculpt_avg_normal(&out.verts, &normals, &affected, center, radius, falloff);
            let push_dir = avg_n.cross(stroke_dir);
            let push_dir = if push_dir.len_sq() > 1e-12 {
                push_dir.normalized()
            } else {
                Vec3::Y
            };
            for (i, v) in out.verts.iter_mut().enumerate() {
                if !in_affected[i] {
                    continue;
                }
                let d = (*v - center).len();
                if d < radius {
                    let w = falloff.evaluate(d, radius);
                    *v = *v + push_dir * (strength * w * w);
                }
            }
        }
        SculptMode::TopologyRake => {
            let stroke = if dir.len_sq() > 1e-12 {
                dir.normalized() * if strength < 0.0 { -1.0 } else { 1.0 }
            } else {
                Vec3::X * if strength < 0.0 { -1.0 } else { 1.0 }
            };
            let orig = out.verts.clone();
            let adjacency = sculpt_adjacency(&out);
            let s = strength.abs().clamp(0.0, 1.0);
            for i in 0..out.verts.len() {
                if !in_affected[i] {
                    continue;
                }
                let d = (orig[i] - center).len();
                if d >= radius || adjacency[i].is_empty() {
                    continue;
                }
                let w = falloff.evaluate_hardness(d, radius, params.hardness);
                let tangential = stroke - normals[i] * stroke.dot(normals[i]);
                let tlen = tangential.len();
                if tlen <= 1e-12 {
                    continue;
                }
                let tdir = tangential * (1.0 / tlen);
                let mut best: Option<(f64, Vec3)> = None;
                for &ni in &adjacency[i] {
                    let edge = orig[ni] - orig[i];
                    let elen = edge.len();
                    if elen <= 1e-12 {
                        continue;
                    }
                    let align = edge.dot(tdir) / elen;
                    if best.is_none_or(|(ba, _)| align > ba) {
                        best = Some((align, edge));
                    }
                }
                if let Some((align, edge)) = best {
                    if align > 0.0 {
                        out.verts[i] = orig[i] + edge * (s * w * align.min(1.0));
                    }
                }
            }
        }
        SculptMode::DrawVectorDisplacement => {
            let vd = params
                .vector_displacement
                .filter(|v| v.len() == out.verts.len())
                .ok_or_else(|| {
                    "[CHECK] sculpt DrawVectorDisplacement requires aligned vector_displacement"
                        .to_string()
                })?;
            let updates = sculpt_vdm_displacements(
                &out.verts,
                &normals,
                &affected,
                center,
                radius,
                strength,
                dir,
                falloff,
                vd,
            );
            for (i, disp) in updates {
                out.verts[i] = out.verts[i] + disp;
            }
        }
        SculptMode::EnhanceDetails => {
            let orig = out.verts.clone();
            let adjacency = sculpt_adjacency(&out);
            let s = strength.clamp(-1.0, 1.0);
            for i in 0..out.verts.len() {
                if !in_affected[i] {
                    continue;
                }
                let d = (orig[i] - center).len();
                if d >= radius || adjacency[i].is_empty() {
                    continue;
                }
                let w = falloff.evaluate_hardness(d, radius, params.hardness);
                let mut avg = Vec3::ZERO;
                for &ni in &adjacency[i] {
                    avg = avg + orig[ni];
                }
                avg = avg * (1.0 / adjacency[i].len() as f64);
                out.verts[i] = orig[i] + (orig[i] - avg) * (s * w);
            }
        }
        SculptMode::MultiresDisplacementEraser => {
            let bp = params
                .base_positions
                .filter(|b| b.len() == out.verts.len())
                .ok_or_else(|| {
                    "[CHECK] sculpt MultiresDisplacementEraser requires aligned base_positions"
                        .to_string()
                })?;
            let adj = sculpt_adjacency(&out);
            let updates = sculpt_multires_displacements(
                &out.verts,
                &affected,
                &adj,
                center,
                radius,
                strength,
                dir,
                falloff,
                bp,
                false,
            );
            for (i, disp) in updates {
                out.verts[i] = out.verts[i] + disp;
            }
        }
        SculptMode::MultiresDisplacementSmear => {
            let bp = params
                .base_positions
                .filter(|b| b.len() == out.verts.len())
                .ok_or_else(|| {
                    "[CHECK] sculpt MultiresDisplacementSmear requires aligned base_positions"
                        .to_string()
                })?;
            let adj = sculpt_adjacency(&out);
            let updates = sculpt_multires_displacements(
                &out.verts,
                &affected,
                &adj,
                center,
                radius,
                strength,
                dir,
                falloff,
                bp,
                true,
            );
            for (i, disp) in updates {
                out.verts[i] = out.verts[i] + disp;
            }
        }
        SculptMode::SceneProject => {
            let tgt = params.project_target.ok_or_else(|| {
                "[CHECK] sculpt SceneProject requires project_target mesh".to_string()
            })?;
            let updates = sculpt_scene_project_displacements(
                &out.verts,
                &normals,
                &affected,
                center,
                radius,
                strength,
                dir,
                falloff,
                tgt,
            );
            for (i, disp) in updates {
                out.verts[i] = out.verts[i] + disp;
            }
        }
        SculptMode::SmoothMask => {
            let s = strength.abs().clamp(0.0, 1.0);
            let nv = out.verts.len();
            if out.sculpt_mask.len() != nv {
                out.sculpt_mask.resize(nv, 0.0);
            }
            let adjacency = sculpt_adjacency(&out);
            let orig_mask = out.sculpt_mask.clone();
            for i in 0..nv {
                if !in_affected[i] {
                    continue;
                }
                let d = (out.verts[i] - center).len();
                if d >= radius || adjacency[i].is_empty() {
                    continue;
                }
                let w = falloff.evaluate_hardness(d, radius, params.hardness);
                let mut seen = std::collections::BTreeSet::new();
                let mut sum = 0.0f64;
                let mut n = 0.0f64;
                for &ni in &adjacency[i] {
                    if seen.insert(ni) {
                        sum += orig_mask[ni] as f64;
                        n += 1.0;
                    }
                }
                if n > 0.0 {
                    out.sculpt_mask[i] =
                        (orig_mask[i] as f64 + (sum / n - orig_mask[i] as f64) * s * w)
                            .clamp(0.0, 1.0) as f32;
                }
            }
        }
        SculptMode::SurfaceSmooth => {
            let orig = out.verts.clone();
            let adjacency = sculpt_adjacency(&out);
            let brush_avg = sculpt_avg_normal(&orig, &normals, &affected, center, radius, falloff);
            let s = strength.abs().clamp(0.0, 1.0);
            for i in 0..out.verts.len() {
                if !in_affected[i] {
                    continue;
                }
                let d = (orig[i] - center).len();
                if d >= radius || adjacency[i].is_empty() {
                    continue;
                }
                let w = falloff.evaluate_hardness(d, radius, params.hardness);
                let mut avg = Vec3::ZERO;
                for &ni in &adjacency[i] {
                    avg = avg + orig[ni];
                }
                avg = avg * (1.0 / adjacency[i].len() as f64);
                let delta = avg - orig[i];
                let tangential = delta - normals[i] * delta.dot(normals[i]);
                let facing_raw = normals[i].dot(brush_avg).clamp(0.0, 1.0);
                let facing_t = ((facing_raw - 0.2) / 0.6).clamp(0.0, 1.0);
                let facing = facing_t * facing_t * (3.0 - 2.0 * facing_t);
                out.verts[i] = orig[i] + tangential * (s * w * 0.5 * facing);
            }
        }
        SculptMode::Blur => {
            if params.color_domain {
                sculpt_color_blur_smear(
                    &mut out,
                    &in_affected,
                    center,
                    radius,
                    strength,
                    dir,
                    falloff,
                    params.hardness,
                    false,
                );
            } else {
                let s = strength.clamp(-1.0, 1.0);
                let orig = out.verts.clone();
                let adj = sculpt_adjacency(&out);
                for i in 0..out.verts.len() {
                    if !in_affected[i] || adj[i].is_empty() {
                        continue;
                    }
                    let d = (orig[i] - center).len();
                    if d >= radius {
                        continue;
                    }
                    let w = falloff.evaluate_hardness(d, radius, params.hardness);
                    let avg = adj[i].iter().map(|&ni| orig[ni]).fold(Vec3::ZERO, |acc, v| acc + v)
                        * (1.0 / adj[i].len() as f64);
                    out.verts[i] = orig[i] + (avg - orig[i]) * (s * w);
                }
            }
        }
        SculptMode::Blob => {
            for (i, v) in out.verts.iter_mut().enumerate() {
                if !in_affected[i] {
                    continue;
                }
                let d = (*v - center).len();
                if d < radius {
                    let w = falloff.evaluate_hardness(d, radius, params.hardness);
                    *v = *v + normals[i] * (strength * w);
                }
            }
        }
        SculptMode::Plane => {
            let plane_n = if dir.len_sq() > 1e-12 {
                dir.normalized()
            } else {
                let mut sum = Vec3::ZERO;
                for (i, v) in out.verts.iter().enumerate() {
                    if !in_affected[i] {
                        continue;
                    }
                    let d = (*v - center).len();
                    if d < radius {
                        sum = sum + normals[i] * falloff.evaluate_hardness(d, radius, params.hardness);
                    }
                }
                if sum.len_sq() > 1e-12 { sum.normalized() } else { Vec3::Z }
            };
            let s = strength.clamp(-1.0, 1.0);
            for (i, v) in out.verts.iter_mut().enumerate() {
                if !in_affected[i] {
                    continue;
                }
                let d = (*v - center).len();
                if d < radius {
                    let w = falloff.evaluate_hardness(d, radius, params.hardness);
                    let signed = (*v - center).dot(plane_n);
                    if plane_within_bounds(signed, params) {
                        *v = *v - plane_n * (signed * s * w);
                    }
                }
            }
        }
        SculptMode::Smear => {
            if params.color_domain {
                sculpt_color_blur_smear(
                    &mut out,
                    &in_affected,
                    center,
                    radius,
                    strength,
                    dir,
                    falloff,
                    params.hardness,
                    true,
                );
            } else {
                let delta = if dir.len_sq() > 1e-12 { dir.normalized() } else { Vec3::Z };
                let orig = out.verts.clone();
                let adj = sculpt_adjacency(&out);
                let mut disp = vec![Vec3::ZERO; out.verts.len()];
                for i in 0..out.verts.len() {
                    if !in_affected[i] {
                        continue;
                    }
                    let d = (orig[i] - center).len();
                    if d < radius {
                        disp[i] = delta * (strength * falloff.evaluate_hardness(d, radius, params.hardness));
                    }
                }
                for i in 0..out.verts.len() {
                    if !in_affected[i] {
                        continue;
                    }
                    let mut sum = disp[i];
                    let mut cnt = 1.0f64;
                    for &ni in &adj[i] {
                        sum = sum + disp[ni];
                        cnt += 1.0;
                    }
                    out.verts[i] = orig[i] + sum * (1.0 / cnt);
                }
            }
        }
        SculptMode::Scrape => {
            let plane_n = if dir.len_sq() > 1e-12 {
                dir.normalized()
            } else {
                let mut sum = Vec3::ZERO;
                for (i, v) in out.verts.iter().enumerate() {
                    if !in_affected[i] {
                        continue;
                    }
                    let d = (*v - center).len();
                    if d < radius {
                        sum = sum + normals[i] * falloff.evaluate_hardness(d, radius, params.hardness);
                    }
                }
                if sum.len_sq() > 1e-12 { sum.normalized() } else { Vec3::Z }
            };
            let s = strength.clamp(-1.0, 1.0);
            for (i, v) in out.verts.iter_mut().enumerate() {
                if !in_affected[i] {
                    continue;
                }
                let d = (*v - center).len();
                if d < radius {
                    let w = falloff.evaluate_hardness(d, radius, params.hardness);
                    let signed = (*v - center).dot(plane_n);
                    if signed > 0.0 && plane_within_bounds(signed, params) {
                        *v = *v - plane_n * (signed * s * w);
                    }
                }
            }
        }
        SculptMode::Trim => {
            let plane_n = if dir.len_sq() > 1e-12 {
                dir.normalized()
            } else {
                let mut sum = Vec3::ZERO;
                for (i, v) in out.verts.iter().enumerate() {
                    if !in_affected[i] {
                        continue;
                    }
                    let d = (*v - center).len();
                    if d < radius {
                        sum = sum + normals[i] * falloff.evaluate_hardness(d, radius, params.hardness);
                    }
                }
                if sum.len_sq() > 1e-12 { sum.normalized() } else { Vec3::Z }
            };
            out = sculpt_trim_boolean(
                &out,
                center,
                plane_n,
                radius,
                params.trim_mode,
                params.trim_depth,
                op_id,
            );
        }
        SculptMode::Simplify => {
            let s = strength.abs().clamp(0.0, 1.0);
            if s > 0.0 {
                let min_edge = if params.simplify_detail_size.is_finite()
                    && params.simplify_detail_size > 0.0
                {
                    params.simplify_detail_size * s
                } else {
                    radius * (0.05 + 0.30 * s)
                };
                out = crate::core::shaping::dyntopo::collapse_short_edges(
                    &out,
                    center,
                    radius,
                    min_edge,
                    op_id,
                );
            }
        }
        SculptMode::TopologySlide => {
            let stroke_dir = (if dir.len_sq() > 1e-12 {
                dir.normalized()
            } else {
                Vec3::X
            }) * if strength < 0.0 { -1.0 } else { 1.0 };
            let s = strength.abs().clamp(0.0, 1.0);
            let orig = out.verts.clone();
            let adjacency = sculpt_adjacency(&out);
            for i in 0..out.verts.len() {
                if !in_affected[i] {
                    continue;
                }
                let d = (orig[i] - center).len();
                if d >= radius || adjacency[i].is_empty() {
                    continue;
                }
                let w = falloff.evaluate_hardness(d, radius, params.hardness);
                let tangential = stroke_dir - normals[i] * stroke_dir.dot(normals[i]);
                let tlen = tangential.len();
                if tlen <= 1e-12 {
                    continue;
                }
                let tdir = tangential * (1.0 / tlen);
                let mut best: Option<(f64, Vec3)> = None;
                for &ni in &adjacency[i] {
                    let edge = orig[ni] - orig[i];
                    let elen = edge.len();
                    if elen <= 1e-12 {
                        continue;
                    }
                    let align = edge.dot(tdir) / elen;
                    if best.is_none_or(|(ba, _)| align > ba) {
                        best = Some((align, edge));
                    }
                }
                if let Some((align, edge)) = best {
                    if align > 0.0 {
                        out.verts[i] = orig[i] + edge * (s * w);
                    }
                }
            }
        }
        SculptMode::Paint => {
            sculpt_paint_colors(
                &mut out,
                &in_affected,
                center,
                radius,
                strength,
                falloff,
                params.hardness,
                params.brush_color.unwrap_or([1.0, 0.0, 0.0, 1.0]),
            );
        }
        SculptMode::Rake => {
            let t_hint = if dir.len_sq() > 1e-12 { dir.normalized() } else { Vec3::X };
            let teeth = if params.rake_teeth >= 2 {
                params.rake_teeth.min(16) as f64
            } else {
                5.0
            };
            for &i in &affected {
                let v = out.verts[i];
                let d = (v - center).len();
                if d < radius {
                    let n = normals[i];
                    let t_proj = t_hint - n * t_hint.dot(n);
                    let t_dir = if t_proj.len_sq() > 1e-12 {
                        t_proj.normalized()
                    } else {
                        orthogonal_tangent(n, Vec3::Z)
                    };
                    let b_dir = t_dir.cross(n).normalized();
                    let lat = (v - center).dot(b_dir) / radius;
                    let cw = (std::f64::consts::PI * teeth * lat).cos();
                    let groove = if cw < 0.0 {
                        -0.82 * (-cw).powf(0.75)
                    } else {
                        0.28 * cw.powf(0.85)
                    };
                    let w = falloff.evaluate_hardness(d, radius, params.hardness);
                    out.verts[i] = v + n * (strength * w * groove);
                }
            }
        }
    }
    Ok(out)
}


