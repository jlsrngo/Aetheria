//! Mesh operator: smooth_repair (`geometry::core::model::ops::smooth_repair`, parity G41 split).

use super::*;

/// Volume-preserving Taubin (lambda/mu) surface smoothing in place.
/// Pins boundary vertices on open shells so rims and holes never shrink.
pub fn taubin_smooth_in_place(mesh: &mut PolyMesh, iters: usize, lambda: f64, mu: f64) {
    if iters == 0 || mesh.verts.is_empty() || mesh.faces.is_empty() {
        return;
    }
    let nv = mesh.verts.len();
    let mut edge_counts: HashMap<(usize, usize), usize> = HashMap::new();
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); nv];
    for f in &mesh.faces {
        let m = f.verts.len();
        if m < 3 {
            continue;
        }
        for i in 0..m {
            let a = f.verts[i];
            let b = f.verts[(i + 1) % m];
            if a >= nv || b >= nv || a == b {
                continue;
            }
            *edge_counts.entry(edge_key(a, b)).or_insert(0) += 1;
            adj[a].push(b);
            adj[b].push(a);
        }
    }
    for nbrs in &mut adj {
        nbrs.sort_unstable();
        nbrs.dedup();
    }
    let mut is_boundary = vec![false; nv];
    for (&(a, b), &cnt) in &edge_counts {
        if cnt < 2 {
            is_boundary[a] = true;
            is_boundary[b] = true;
        }
    }
    let mut buf = vec![Vec3::ZERO; nv];
    for _ in 0..iters {
        for &factor in &[lambda, mu] {
            for i in 0..nv {
                if is_boundary[i] || adj[i].is_empty() {
                    buf[i] = mesh.verts[i];
                    continue;
                }
                let mut avg = Vec3::ZERO;
                for &nb in &adj[i] {
                    avg = avg + mesh.verts[nb];
                }
                avg = avg * (1.0 / adj[i].len() as f64);
                buf[i] = mesh.verts[i] + (avg - mesh.verts[i]) * factor;
            }
            mesh.verts.copy_from_slice(&buf);
        }
    }
}

/// Repairs mesh topology via [`crate::repair::repair_topology`] (welding, duplicate/degenerate
/// removal, non-manifold fin pruning, pinch-vertex splitting, BFS winding harmonization, open-hole
/// capping, and outward winding) plus optional cotangent-Laplacian fairing (`smooth_iters`).
pub fn repair_mesh(
    mesh: &PolyMesh,
    weld_tol: f64,
    smooth_iters: usize,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if mesh.verts.is_empty() || mesh.faces.is_empty() {
        return Err("repair: empty mesh".into());
    }
    if !weld_tol.is_finite() || weld_tol < 0.0 {
        return Err(format!("repair: weld tolerance must be finite and >= 0 (got {weld_tol})"));
    }
    let diag = mesh.aabb().size().len().max(1e-6);
    let tol = if weld_tol > 0.0 { weld_tol } else { diag * 1e-6 };
    let (mut repaired, _stats) = crate::repair::repair_topology(mesh, tol, 0.0, true, op_id);
    if repaired.faces.is_empty() {
        return Err("repair: all faces were degenerate".into());
    }
    if smooth_iters > 0 {
        let tau = (smooth_iters as f64 * 0.0025).clamp(0.001, 0.05);
        repaired = crate::repair::fair_mesh_cotangent(&repaired, tau, 40.0, true);
    }
    Ok(repaired)
}

/// Bridges two disjoint selected faces/regions with a smooth multi-segment watertight tube,
/// removing the interior cap faces and stitching intermediate rings with optional radial bulge (`profile`).
pub fn bridge_face_loops(
    mesh: &PolyMesh,
    sel_a: &FaceSelector,
    sel_b: &FaceSelector,
    segs: usize,
    profile: f64,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if !profile.is_finite() {
        return Err(format!("bridge: profile must be finite (got {profile})"));
    }
    let faces_a = sel_a.select(mesh);
    let faces_b = sel_b.select(mesh);
    if faces_a.is_empty() || faces_b.is_empty() {
        return Err("bridge: both face selectors must match at least one face".into());
    }
    let set_a: HashSet<usize> = faces_a.iter().copied().collect();
    let set_b: HashSet<usize> = faces_b.iter().copied().collect();
    if set_a.iter().any(|f| set_b.contains(f)) {
        return Err("bridge: selected face sets A and B must be disjoint".into());
    }

    let extract_boundary_loop = |face_ids: &[usize]| -> Result<(Vec<usize>, Vec3, Vec3), String> {
        let mut dir_edges: HashMap<(usize, usize), usize> = HashMap::new();
        let mut n_sum = Vec3::ZERO;
        let mut c_sum = Vec3::ZERO;
        let mut area_sum = 0.0;
        for &fi in face_ids {
            let area = mesh.face_area(fi).max(1e-12);
            n_sum = n_sum + mesh.face_normal(fi) * area;
            c_sum = c_sum + mesh.face_centroid(fi) * area;
            area_sum += area;
            let vs = &mesh.faces[fi].verts;
            for i in 0..vs.len() {
                let u = vs[i];
                let v = vs[(i + 1) % vs.len()];
                if let Some(rev) = dir_edges.get_mut(&(v, u)) {
                    if *rev > 0 {
                        *rev -= 1;
                        if *rev == 0 {
                            dir_edges.remove(&(v, u));
                        }
                        continue;
                    }
                }
                *dir_edges.entry((u, v)).or_insert(0) += 1;
            }
        }
        let mut next_map: HashMap<usize, usize> = HashMap::new();
        for (&(u, v), &cnt) in &dir_edges {
            if cnt > 0 {
                next_map.insert(u, v);
            }
        }
        if next_map.len() < 3 {
            return Err("bridge: selected region has no valid boundary loop".into());
        }
        let start = *next_map.keys().min().ok_or("bridge: empty boundary")?;
        let mut lp = Vec::with_capacity(next_map.len());
        let mut cur = start;
        for _ in 0..next_map.len() {
            lp.push(cur);
            cur = *next_map.get(&cur).ok_or("bridge: disconnected boundary loop")?;
        }
        if cur != start {
            return Err("bridge: selected region must have a single closed boundary loop".into());
        }
        let normal = n_sum.normalized();
        let centroid = c_sum * (1.0 / area_sum.max(1e-12));
        Ok((lp, normal, centroid))
    };

    let (loop_a, norm_a, cen_a) = extract_boundary_loop(&faces_a)?;
    let (mut loop_b, norm_b, cen_b) = extract_boundary_loop(&faces_b)?;
    if loop_a.len() != loop_b.len() {
        return Err(format!(
            "bridge: boundary loops must have equal vertex counts (got {} vs {})",
            loop_a.len(),
            loop_b.len()
        ));
    }

    loop_b.reverse();
    let n = loop_a.len();
    let mut best_shift = 0usize;
    let mut best_cost = f64::INFINITY;
    for shift in 0..n {
        let mut cost = 0.0;
        for i in 0..n {
            let pa = mesh.verts[loop_a[i]];
            let pb = mesh.verts[loop_b[(i + shift) % n]];
            cost += (pb - pa).len_sq();
        }
        if cost < best_cost {
            best_cost = cost;
            best_shift = shift;
        }
    }
    loop_b.rotate_left(best_shift);

    let mut out = mesh.clone();
    let mut kept_faces = Vec::with_capacity(out.faces.len());
    for (fi, f) in out.faces.into_iter().enumerate() {
        if !set_a.contains(&fi) && !set_b.contains(&fi) {
            kept_faces.push(f);
        }
    }
    out.faces = kept_faces;

    let segs = segs.clamp(1, 32);
    let dist = (cen_b - cen_a).len().max(1e-6);
    let tang_scale = dist * 0.45;
    let ta = norm_a * tang_scale;
    let tb = (norm_b * -1.0) * tang_scale;

    let mut rings: Vec<Vec<usize>> = Vec::with_capacity(segs + 1);
    rings.push(loop_a.clone());
    for s in 1..segs {
        let t = s as f64 / segs as f64;
        let t2 = t * t;
        let t3 = t2 * t;
        let h00 = 2.0 * t3 - 3.0 * t2 + 1.0;
        let h10 = t3 - 2.0 * t2 + t;
        let h01 = -2.0 * t3 + 3.0 * t2;
        let h11 = t3 - t2;
        let bulge = (std::f64::consts::PI * t).sin() * profile;
        let ring_center = cen_a * h00 + ta * h10 + cen_b * h01 + tb * h11;
        let mut ring = Vec::with_capacity(n);
        for i in 0..n {
            let pa = mesh.verts[loop_a[i]];
            let pb = mesh.verts[loop_b[i]];
            let base = pa * h00 + ta * h10 + pb * h01 + tb * h11;
            let radial = base - ring_center;
            let p = base + radial * bulge;
            ring.push(out.add_vert(p));
        }
        rings.push(ring);
    }
    rings.push(loop_b);

    for s in 0..segs {
        let r0 = &rings[s];
        let r1 = &rings[s + 1];
        for i in 0..n {
            let j = (i + 1) % n;
            out.add_face(smallvec![r0[i], r0[j], r1[j], r1[i]], op_id, Some("bridge"));
        }
    }
    out.ensure_outward_winding();
    Ok(out)
}
